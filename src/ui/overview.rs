// SPDX-License-Identifier: GPL-3.0-only
//! The Overview (OverviewScreen.kt, OverviewRepository.kt): the server, its numbers, what needs
//! attention and the health checks. Everything here is read-only; the rows lead to the screens where
//! things can be changed. Pull down (or the refresh button) to check everything again now.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::ApiError;
use crate::api::health::{HealthCheck, HealthId, HealthState};
use crate::api::summary::{self, Attention, Severity, Summary};
use crate::data::{prefs, session};
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::parts;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// The Overview of one server: the last summary, whether it's loading, and the last error.
#[derive(Clone, Default)]
pub struct OverviewState {
    pub summary: Option<Summary>,
    pub loading: bool,
    pub error: Option<ApiError>,
}

type Watchers = RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>>;

thread_local! {
    static STATES: RefCell<HashMap<String, OverviewState>> = RefCell::new(HashMap::new());
    static WATCHERS: Watchers = const { RefCell::new(Vec::new()) };
}

pub fn state(id: &str) -> OverviewState {
    STATES.with(|s| s.borrow().get(id).cloned().unwrap_or_default())
}

/// The last summary of the active server (Invites reads the homeserver address from it).
pub fn summary_of_active() -> Option<Summary> {
    session::active().and_then(|s| state(&s.id).summary)
}

fn set(id: &str, f: impl FnOnce(&mut OverviewState)) {
    STATES.with(|s| f(s.borrow_mut().entry(id.to_string()).or_default()));
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

fn watch(owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

pub fn forget(id: &str) {
    STATES.with(|s| s.borrow_mut().remove(id));
    summary::media_forget(id);
}

/// Reloads the active server's Overview, unless it loaded less than 30 seconds ago (or `force`).
/// Everything but the media usage is shown first; the media usage follows (a total younger than 10
/// minutes is reused unless forced).
/// The size class of the Overview's heading for a name of [chars] characters: the display size
/// holds about 8 characters next to the refresh button on a 360 px wide phone, each smaller step
/// about a third more.
fn name_class(chars: usize) -> Option<&'static str> {
    match chars {
        0..=8 => None,
        9..=11 => Some("len-m"),
        12..=15 => Some("len-l"),
        _ => Some("len-xl"),
    }
}

fn fit_name(label: &gtk::Label, text: &str) {
    let class = name_class(text.chars().count());
    for c in ["len-m", "len-l", "len-xl"] {
        if Some(c) == class {
            label.add_css_class(c);
        } else {
            label.remove_css_class(c);
        }
    }
    // These sizes fill the line at normal text size, so they don't grow with the text (the smallest, for
    // names that take two lines, a little). And no hyphen where a name breaks: it would look like a part of it.
    let scale = label.settings().gtk_xft_dpi() as f64 / (96.0 * 1024.0);
    let most = if class == Some("len-xl") { 1.25 } else { 1.0 };
    let a = gtk::pango::AttrList::new();
    a.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    if scale > most {
        a.insert(gtk::pango::AttrFloat::new_scale(most / scale));
    }
    label.set_attributes(Some(&a));
}

pub fn refresh(force: bool) {
    let Some(c) = session::client() else { return };
    let id = c.server().id.clone();
    let cur = state(&id);
    if cur.loading || (!force && cur.summary.as_ref().is_some_and(|s| fmt::now_ms() - s.loaded_at < 30_000)) {
        return;
    }
    set(&id, |s| s.loading = true);
    rt::spawn_local(async move {
        let c2 = c.clone();
        let r = rt::run(async move { summary::load(&c2, true, false, force).await }).await;
        match r {
            Ok(mut base) => {
                let key = summary::media_key(&c);
                let reuse = if force { None } else { summary::media_fresh(&key) };
                base.media = reuse.or_else(|| summary::media_last(&key));
                let loaded_at = base.loaded_at;
                session::report_status(&id, base.status.clone());
                set(&id, |s| {
                    s.summary = Some(base);
                    s.loading = reuse.is_none();
                    s.error = None;
                });
                if reuse.is_none() {
                    let c3 = c.clone();
                    let media = rt::run(async move { summary::load_media_totals(&c3).await }).await;
                    set(&id, |s| {
                        // Only onto the summary this total was loaded for: a newer refresh brings its own.
                        if let Some(sm) = s.summary.as_mut().filter(|sm| sm.loaded_at == loaded_at) {
                            sm.media = media;
                        }
                        s.loading = false;
                    });
                }
            }
            Err(e) => {
                session::report_error(&anyhow::Error::new(e.clone()));
                set(&id, |s| {
                    s.loading = false;
                    s.error = Some(e);
                });
            }
        }
    });
}

pub fn health_title(id: HealthId) -> &'static str {
    match id {
        HealthId::Synapse => t("Synapse"),
        HealthId::WellKnownClient => t("Client discovery"),
        HealthId::WellKnownServer => t("Server discovery"),
        HealthId::Federation => t("Federation"),
        HealthId::Rtc => t("Calls (MatrixRTC)"),
        HealthId::LargeRequest => t("Large requests"),
        HealthId::RtcSfu => t("LiveKit media server"),
    }
}

fn health_explanation(c: &HealthCheck) -> &'static str {
    use HealthState::*;
    match (c.id, c.state) {
        (HealthId::Synapse, Pass) => t("The admin API answers at the address saved in SynapseCtrl"),
        (HealthId::Synapse, _) => t("The admin API doesn't answer"),
        (HealthId::WellKnownClient, Pass) => t("/.well-known/matrix/client points apps to your server, and it answers"),
        (HealthId::WellKnownClient, Warn) => t("/.well-known/matrix/client names a server, but that address doesn't answer like Synapse"),
        (HealthId::WellKnownClient, _) => t("/.well-known/matrix/client is missing or wrong, so apps can't find your server from your user IDs"),
        (HealthId::WellKnownServer, Pass) => t("/.well-known/matrix/server tells other servers where to reach yours"),
        (HealthId::WellKnownServer, _) => t("No /.well-known/matrix/server: other servers try port 8448 on your server name"),
        (HealthId::Federation, Pass) => t("Other servers can reach yours: it answers with its version and signing keys"),
        (HealthId::Federation, Warn) => t("Your server answers other servers, but its signing keys don't match its name"),
        (HealthId::Federation, _) => t("Other servers can't reach yours where discovery points them"),
        (HealthId::Rtc, Pass) => t("Client discovery lists your LiveKit service, and it answers"),
        (HealthId::Rtc, Warn) => t("Your LiveKit service answers with an error"),
        (HealthId::Rtc, _) => t("No working LiveKit service: calls in Element X won't connect"),
        (HealthId::LargeRequest, Pass) => t("A 300 kB test request reached Synapse through your public address"),
        (HealthId::LargeRequest, Fail) => t("Your reverse proxy rejects large requests before they reach Synapse: uploads, key backups and long messages fail in chat apps. Check its upload size limit and its temporary folder for request bodies."),
        (HealthId::LargeRequest, _) => t("The large test request got an answer that isn't from Synapse, or was cut off"),
        (HealthId::RtcSfu, Pass) => t("LiveKit itself answers its health check next to the call service"),
        (HealthId::RtcSfu, Warn) => t("LiveKit's address answers with a server error: calls may not connect"),
        (HealthId::RtcSfu, Fail) => t("LiveKit doesn't answer or says it isn't ready: calls won't connect"),
        (HealthId::RtcSfu, Skip) => t("Couldn't find LiveKit next to the call service, so it wasn't checked. That's normal when it has its own address."),
    }
}

fn health_row(c: &HealthCheck) -> adw::ActionRow {
    let (icon, kind) = match c.state {
        HealthState::Pass => ("object-select-symbolic", "ok"),
        HealthState::Warn => ("dialog-warning-symbolic", "warn"),
        HealthState::Fail => ("dialog-error-symbolic", "critical"),
        HealthState::Skip => ("dialog-information-symbolic", ""),
    };
    let exp = health_explanation(c);
    let sub = if c.detail.trim().is_empty() { exp.to_string() } else { format!("{exp}\n{}", c.detail) };
    let r = widgets::row(health_title(c.id), Some(&sub), Some(icon));
    r.set_subtitle_lines(8);
    parts::tint(&r, kind);
    r
}

fn severity_icon(s: Severity) -> (&'static str, &'static str) {
    match s {
        Severity::Critical => ("dialog-error-symbolic", "critical"),
        Severity::Warning => ("dialog-warning-symbolic", "warn"),
        Severity::Info => ("dialog-information-symbolic", ""),
    }
}

fn attention_row(win: &Window, a: &Attention) -> adw::ActionRow {
    let (_, kind) = severity_icon(a.severity());
    let w = win.clone();
    let r = match a {
        Attention::HealthFailing(checks) => {
            let names: Vec<&str> = checks.iter().map(|c| health_title(c.id)).collect();
            widgets::row(&p("{n} health check failing", "{n} health checks failing", checks.len() as i64, &[]), Some(&names.join(", ")), Some("dialog-error-symbolic"))
        }
        Attention::Reports(n) => widgets::nav_row(&p("{n} event report", "{n} event reports", *n, &[]), Some(t("Reported messages waiting for a look")), Some("mail-mark-important-symbolic"), move || w.select_tab("reports")),
        Attention::FederationFailing(d) => {
            let list: Vec<String> = d.iter().take(4).cloned().collect();
            widgets::nav_row(&p("{n} server not reachable over federation", "{n} servers not reachable over federation", d.len() as i64, &[]), Some(&list.join(", ")), Some("network-workgroup-symbolic"), move || crate::ui::reports::open_federation(&w))
        }
        Attention::MediaOver(bytes, limit) => widgets::nav_row(
            &f("Local media at {a0}", &[("a0", &fmt::bytes(*bytes))]),
            Some(&f("Over your limit of {a0} (set it in Notifications)", &[("a0", &fmt::bytes(*limit))])),
            Some("drive-harddisk-symbolic"),
            move || w.select_tab("media"),
        ),
        Attention::BackgroundRunning(names) => widgets::row(t("Database updates running"), Some(&names.join(", ")), Some("view-refresh-symbolic")),
    };
    parts::tint(&r, kind);
    r
}

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    head.set_margin_start(20);
    head.set_margin_end(20);
    head.set_margin_top(18);
    head.set_margin_bottom(14);
    let status = gtk::Label::builder().xalign(0.0).css_classes(["ov-status"]).build();
    let name_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    // The server's name shows whole: the text gets smaller for longer names ([fit_name]) and, if it
    // still doesn't fit next to the button, takes a second line. Only past two lines it shortens.
    let name = gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ov-display"]).build();
    name_row.append(&name);
    let refresh_btn = parts::square_button("view-refresh-symbolic", t("Check again"), || refresh(true));
    name_row.append(&refresh_btn);
    let version = gtk::Label::builder().xalign(0.0).css_classes(["mono", "dim-label"]).build();
    head.append(&status);
    head.append(&name_row);
    head.append(&version);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let col = widgets::column();
    col.append(&parts::connection_banner(win));
    col.append(&body);
    col.append(&parts::end_spacer());
    let sc = widgets::scroll(&col);
    crate::ui::pull::on_pull(&sc, || refresh(true));
    outer.append(&crate::ui::fold::Fold::new(&head, &sc));

    let fill = {
        let (win, body, status, name, version) = (win.clone(), body.clone(), status.clone(), name.clone(), version.clone());
        move || {
            let server = session::active();
            let conn = session::connection();
            let st = server.as_ref().map(|s| state(&s.id)).unwrap_or_default();
            let online = conn.status.is_some() && conn.error.is_none();
            // (No answer and no error yet, as long as the keyring's question is up: not offline.)
            let asked = conn.error.is_none();
            status.set_label(&f("Synapse · {a0}", &[("a0", &if online { t("Online") } else if asked { t("Connecting…") } else { t("Offline") })]));
            if online || asked { status.remove_css_class("offline") } else { status.add_css_class("offline") }
            let shown = server.as_ref().map(|s| s.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| t("Overview").into());
            // For checking on a device: SYNAPSECTRL_NAME=<text> shows that as the server's name.
            let shown = crate::hook!("SYNAPSECTRL_NAME").unwrap_or(shown);
            fit_name(&name, &shown);
            name.set_label(&shown);
            let v = st.summary.as_ref().map(|s| s.status.version.clone()).or(conn.status.as_ref().map(|s| s.version.clone())).or(server.as_ref().map(|s| s.version.clone())).unwrap_or_default();
            version.set_label(&if v.is_empty() { String::new() } else { f("Synapse {a0}", &[("a0", &v)]) });
            version.set_visible(!v.is_empty());
            while let Some(c) = body.first_child() {
                body.remove(&c);
                crate::ui::release::removed(&c);
            }
            let Some(server) = server else { return };
            match &st.summary {
                None => match (&st.error, st.loading) {
                    (Some(e), false) => body.append(&parts::error_block(&anyhow::Error::new(e.clone()), || refresh(true))),
                    _ => body.append(&widgets::loading()),
                },
                Some(s) => {
                    let total = s.users_total.unwrap_or(0);
                    let fraction = if total > 0 { s.users_active.unwrap_or(0) as f64 / total as f64 } else { 0.0 };
                    let line = s.users_deactivated.map(|d| f("{a0} deactivated · {a1} in total", &[("a0", &fmt::count(d)), ("a1", &fmt::count(total))]));
                    body.append(&parts::ring_hero(&s.users_active.map(fmt::count).unwrap_or_else(|| "—".into()), t("Users"), fraction, line.as_deref()));
                    let stats = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                    stats.set_homogeneous(true);
                    // Large text: three tiles side by side would break their words, so one under the other.
                    if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 115 * 1024) {
                        stats.set_orientation(gtk::Orientation::Vertical);
                    }
                    stats.set_margin_start(20);
                    stats.set_margin_end(20);
                    stats.set_margin_top(4);
                    stats.append(&parts::stat_tile(t("Rooms"), &s.rooms.map(fmt::count).unwrap_or_else(|| "—".into()), None));
                    let media_sub = s.media.map(|m| if m.partial { f("{a0}+ files (biggest users)", &[("a0", &fmt::count(m.count))]) } else { f("{a0} files", &[("a0", &fmt::count(m.count))]) });
                    stats.append(&parts::stat_tile(t("Local media"), &s.media.map(|m| fmt::bytes(m.bytes)).unwrap_or_else(|| "—".into()), media_sub.as_deref()));
                    stats.append(&parts::stat_tile(t("Reports"), &s.reports_total.map(fmt::count).unwrap_or_else(|| "—".into()), Some(t("Event reports"))));
                    // (A third of the screen is less than "Ereignismeldungen" needs.)
                    if stats.orientation() == gtk::Orientation::Horizontal {
                        let mut tile = stats.first_child();
                        while let Some(b) = tile {
                            if let Some(l) = b.last_child().and_downcast::<gtk::Label>() {
                                crate::ui::fit::when_sized(&l, |l, width| widgets::word_fits(l, (width.min(760) - 2 * 20 - 2 * 10) / 3 - 2 * 14));
                            }
                            tile = b.next_sibling();
                        }
                    }
                    body.append(&stats);
                    let attention = Attention::of(s, prefs::load().media_threshold_bytes());
                    if !attention.is_empty() {
                        let g = Group::new(Some(t("Needs attention")));
                        for a in &attention {
                            g.add(&attention_row(&win, a));
                        }
                        body.append(&g.root);
                    }
                    let g = Group::new(Some(t("Health checks"))).with_footer(t("Checked from your phone against your server's public addresses, without any outside tester. The large-request test sends about 300 kB without signing in, which Synapse refuses, so nothing changes on your server; it's repeated every 3 hours at most (every 30 minutes while it fails). Pull down to check everything again now."));
                    for c in &s.health {
                        g.add(&health_row(c));
                    }
                    if s.health.is_empty() {
                        g.add(&widgets::row(t("Health checks couldn't run"), None, Some("dialog-information-symbolic")));
                    }
                    body.append(&g.root);
                }
            }
            let g = Group::new(Some(t("Server")));
            let w = win.clone();
            g.add(&widgets::nav_row(t("Invites"), Some(t("Registration tokens, and sharing an invite")), Some("contact-new-symbolic"), move || crate::ui::invites::open(&w, false)));
            let w = win.clone();
            g.add(&widgets::nav_row(t("Federation"), Some(t("The servers yours talks to, and resetting failed connections")), Some("network-workgroup-symbolic"), move || crate::ui::reports::open_federation(&w)));
            if !server.read_only {
                let w = win.clone();
                g.add(&widgets::nav_row(t("Server notice"), Some(t("Send a message to one user or to everyone")), Some("mail-send-symbolic"), move || crate::ui::notice::open(&w, "")));
            }
            body.append(&g.root);
        }
    };
    let fill = Rc::new(fill);
    fill();
    let f2 = fill.clone();
    watch(&outer, move || f2());
    let f3 = fill.clone();
    let o = outer.downgrade();
    session::watch_connection(&outer, move || {
        f3();
        // The banner's Retry worked, and nothing was loaded yet: load it now.
        let failed = session::active().map(|s| state(&s.id)).is_some_and(|s| s.error.is_some() && s.summary.is_none() && !s.loading);
        if failed && session::connection().error.is_none() && o.upgrade().is_some_and(|o| o.is_mapped()) {
            refresh(true);
        }
    });
    let f4 = fill.clone();
    session::watch_active(&outer, move || {
        f4();
        refresh(false);
    });
    let f5 = fill.clone();
    prefs::watch(&outer, move |_| f5());
    refresh(false);
    // Coming back to the Overview refreshes it when it's older than 30 seconds.
    outer.connect_map(|_| refresh(false));
    outer.upcast()
}
