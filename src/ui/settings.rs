// SPDX-License-Identifier: GPL-3.0-only
//! Settings (SettingsScreen.kt): notifications, appearance, privacy and security (the app lock), and
//! backing up the settings (SettingsBackup.kt, BackupGroup.kt); and the server list (ServersScreen.kt).

use std::rc::Rc;

use adw::prelude::*;
use serde_json::{Value, json};

use crate::ui::backup_whole;
use crate::api::Synapse;
use crate::data::{fprint, lock, prefs, servers, session};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::lock as lock_ui;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

thread_local! {
    /// The fingerprint row that shows now: this page is built anew every time it shows.
    static FP_ROW: std::cell::RefCell<gtk::glib::WeakRef<adw::SwitchRow>> = std::cell::RefCell::new(gtk::glib::WeakRef::new());
}

fn sync_fp_row() {
    if let Some(r) = FP_ROW.with(|r| r.borrow().upgrade()) {
        r.set_active(lock::biometric_enabled());
    }
}

pub fn open(win: &Window) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let fill: Rc<dyn Fn()> = {
        let (holder, win) = (holder.clone(), win.clone());
        Rc::new(move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            holder.append(&content(&win));
        })
    };
    fill();
    let (page, _) = widgets::page(t("Settings"), &widgets::scroll(&holder));
    // The lock may have been turned on or off on a PIN screen: show it as it is now.
    let f2 = fill.clone();
    page.connect_showing(move |_| f2());
    win.push(&page);
}

fn content(win: &Window) -> gtk::Box {
    let body = widgets::column();
    let s = prefs::load();

    let g = Group::new(Some(t("Notifications")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Notifications"), Some(t("Background checks, push through ntfy, what to notify about")), Some("preferences-system-notifications-symbolic"), move || crate::ui::notifications::open(&w)));
    body.append(&g.root);

    let g = Group::new(Some(t("Appearance")));
    g.add(&widgets::choice_row(
        win,
        t("Theme"),
        Some("weather-clear-night-symbolic"),
        vec![("system".to_string(), t("Follow system").to_string()), ("light".into(), t("Light").into()), ("dark".into(), t("Dark").into()), ("black".into(), t("Pure black").into())],
        s.theme.clone(),
        |v| {
            prefs::update(|p| p.theme = v.clone());
            crate::theme::apply(&v);
        },
    ));
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("preferences-color-symbolic"), s.wallpaper_colour, |on| {
        let p = prefs::update(|p| p.wallpaper_colour = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), Some("view-restore-symbolic"), s.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    body.append(&g.root);

    let lock_on = lock::enabled();
    let footer = if lock_on && s.notify_polling {
        t("Background checks are on, so they can still reach your servers while SynapseCtrl is locked: your admin access tokens are then only encrypted with the keyring, as without the app lock. Turn off background checks in Notifications to keep them sealed with your PIN too. SynapseCtrl has no analytics or tracking.")
    } else {
        t("SynapseCtrl has no analytics or tracking. It only talks to your own Synapse servers and, for the health checks, the public addresses they name. With push through ntfy on, it also connects to the ntfy server you chose.")
    };
    let g = Group::new(Some(t("Privacy and security"))).with_footer(footer);
    let w = win.clone();
    let sw = widgets::switch_row(t("App lock"), Some(t("Ask for an app PIN (and optionally your fingerprint) when opening SynapseCtrl. While locked, your admin access tokens stay encrypted with the PIN and nothing is sent to your servers, unless you turned on background checks")), Some("system-lock-screen-symbolic"), lock_on, move |on| {
        if on == lock::enabled() {
            return;
        }
        lock_ui::pin_request(&w, if on { lock_ui::Request::Enable } else { lock_ui::Request::Disable }, || {});
    });
    g.add(&sw);
    sw.connect_map(|r| r.set_active(lock::enabled()));
    if lock_on {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Change app PIN"), Some(&f("At least {a0} digits, separate from your phone's PIN", &[("a0", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || lock_ui::pin_request(&w, lock_ui::Request::Change, || {})));
        let w = win.clone();
        let bio = widgets::switch_row(t("Unlock with fingerprint"), Some(t("Your fingerprint, checked by the phone itself. The PIN is still needed after a restart and every 72 hours.")), Some("auth-fingerprint-symbolic"), lock::biometric_enabled(), move |on| {
            if on == lock::biometric_enabled() {
                return;
            }
            if !on {
                lock::disable_biometric();
                return;
            }
            let w = w.clone();
            rt::spawn_local(async move {
                if !fprint::available().await {
                    w.toast(t("Set up a fingerprint on this phone first"));
                    return sync_fp_row();
                }
                // (Left without the PIN: the row is right again when this page shows, below.)
                let w2 = w.clone();
                lock_ui::pin_request(&w, lock_ui::Request::Fingerprint, move || {
                    let (w, at, front) = (w2.clone(), lock::locks(), w2.widget().clone());
                    w.toast(t("Touch the fingerprint sensor"));
                    let stays = lock_ui::page_stays(&w);
                    rt::spawn_local(async move {
                        let matched = fprint::ask(None, || lock::locks() == at && front.is_active() && stays()).await == fprint::Answer::Match;
                        // (No answer about the fingers: nothing to compare with at the next lock.)
                        let fingers = if matched { fprint::fingers().await.filter(|f| !f.is_empty()) } else { None };
                        let ok = lock::locks() == at && fingers.is_some_and(|f| lock::enable_biometric(&f));
                        if !ok && lock::locks() == at {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        sync_fp_row();
                    });
                });
            });
        });
        FP_ROW.with(|r| r.replace(bio.downgrade()));
        bio.connect_map(|r| r.set_active(lock::biometric_enabled()));
        g.add(&bio);
        let b2 = bio.clone();
        rt::spawn_local(async move {
            if !fprint::available().await && !lock::biometric_enabled() {
                b2.set_subtitle(t("Set up a fingerprint on this phone first"));
            }
        });
        g.add(&widgets::choice_row(
            win,
            t("Lock again"),
            Some("alarm-symbolic"),
            vec![
                ("IMMEDIATELY".to_string(), t("As soon as you leave the app").to_string()),
                ("MINUTE_1".into(), t("After 1 minute away").into()),
                ("MINUTES_5".into(), t("After 5 minutes away").into()),
                ("MINUTES_15".into(), t("After 15 minutes away").into()),
                ("HOUR_1".into(), t("After 1 hour away").into()),
                ("RESTART".into(), t("Only when the app restarts").into()),
            ],
            s.lock_timeout.clone(),
            |v| {
                prefs::update(|p| p.lock_timeout = v);
            },
        ));
        g.add(&widgets::switch_row(t("Confirm changes"), Some(t("Ask for your fingerprint or app PIN before anything that changes a server: users, invites, rooms, media and reports. Once confirmed, the next minute doesn't ask again")), Some("security-high-symbolic"), s.lock_changes, |on| {
            prefs::update(|p| p.lock_changes = on);
        }));
    }
    // No "Hide in screenshots" / "Hide in recent apps": Phosh can't do either, so the switches would
    // promise something that doesn't happen (the values stay in settings files, as on Android).
    body.append(&g.root);

    body.append(&backup_group(win));
    body
}

// ---------------------------------------------------------------- back up and restore

const APP: &str = "SynapseCtrl";
const FORMAT: i64 = 1;
const MAX_BYTES: u64 = 64 * 1024;

/// SynapseCtrl's own settings as a file (SettingsBackups.export): the two privacy switches and what
/// the background checks notify about. Never servers, tokens, the PIN, certificates or the push address.
fn to_json(p: &prefs::Prefs) -> String {
    let mut events: Vec<&String> = p.notify_events.iter().collect();
    events.sort();
    let v = json!({
        "app": APP,
        "format": FORMAT,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "createdAt": crate::fmt::iso_now(),
        "hideScreenshots": p.hide_screenshots,
        "hideRecents": p.hide_recents,
        "intervalMinutes": p.notify_interval,
        "events": events,
        "mediaThresholdGb": p.media_threshold_gb,
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

enum Parse {
    Ok(Value),
    Invalid,
    TooNew,
}

fn parse(text: &str) -> Parse {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Parse::Invalid };
    if v.get("app").and_then(|a| a.as_str()) != Some(APP) {
        return Parse::Invalid;
    }
    match v.get("format").and_then(|f| f.as_i64()) {
        Some(f) if f > FORMAT => Parse::TooNew,
        Some(f) if f >= 1 => Parse::Ok(v),
        _ => Parse::Invalid,
    }
}

fn interval_of(v: &Value) -> Option<u32> {
    v.get("intervalMinutes").and_then(|x| x.as_u64()).map(|x| x as u32).filter(|x| prefs::INTERVALS.contains(x))
}

fn media_of(v: &Value) -> Option<u32> {
    v.get("mediaThresholdGb").and_then(|x| x.as_u64()).map(|x| x as u32).filter(|x| prefs::MEDIA_THRESHOLDS.contains(x))
}

fn events_of(v: &Value) -> Option<Vec<String>> {
    v.get("events").and_then(|e| e.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).filter(|x| prefs::EVENTS.contains(x)).map(str::to_string).collect())
}

/// What the file is made of, each with what is said when some of it couldn't be read.
fn made_of() -> [(std::path::PathBuf, &'static str); 1] {
    [(crate::data::prefs::path(), t("Settings: some are back to what they were at the start. Check them."))]
}

/// False, with the reason shown, while something of it can't be opened.
fn can(win: &Window, title: &str) -> bool {
    backup_whole::can(win.widget(), title, &made_of(), false)
}

fn backup_group(win: &Window) -> gtk::Box {
    let g = Group::new(Some(t("Back up and restore"))).with_footer(t("A small file with SynapseCtrl's own settings: the two privacy switches, and what the background checks notify about, how often and the media limit. Your servers, access tokens, app PIN and trusted certificates are never in it. Restoring never touches the app lock, never turns background checks or push on or off, and never turns a privacy switch off."));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Save settings to a file"), Some(t("Pick where to keep it")), Some("document-save-symbolic"), move || {
        if !can(&w, t("No file was written")) {
            return;
        }
        let d = gtk::FileDialog::builder().title(t("Save settings to a file")).initial_name(format!("synapsectrl-settings-{}.json", crate::fmt::file_date())).build();
        lock_ui::expect_return();
        let w2 = w.clone();
        d.save(Some(w.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(file) = r else { return };
            let text = to_json(&prefs::load());
            if !can(&w2, t("No file was written")) {
                return;
            }
            let ok = file.path().is_some_and(|p| crate::data::save_as::write(&p, text.as_bytes()).is_ok());
            if ok && backup_whole::said_missing(w2.widget(), &made_of()) {
                return;
            }
            w2.toast(if ok { t("Settings saved") } else { t("Couldn't save the file") });
        });
    }));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Restore settings from a file"), Some(t("Shows what will change and asks first")), Some("document-open-symbolic"), move || {
        if !can(&w, t("Nothing was restored")) {
            return;
        }
        let d = gtk::FileDialog::builder().title(t("Restore settings from a file")).build();
        lock_ui::expect_return();
        let w2 = w.clone();
        d.open(Some(w.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(file) = r else { return };
            // A settings file is well under a kilobyte; anything far bigger isn't one.
            let text = file.path().and_then(|p| if std::fs::metadata(&p).ok()?.len() > MAX_BYTES { None } else { std::fs::read_to_string(p).ok() });
            let v = match text.as_deref().map(parse) {
                Some(Parse::Ok(v)) => v,
                Some(Parse::TooNew) => {
                    w2.toast(t("That file was made by a newer SynapseCtrl. Update the app first."));
                    return;
                }
                _ => {
                    w2.toast(t("That isn't a SynapseCtrl settings file"));
                    return;
                }
            };
            let mut lines = vec![];
            if v.get("hideScreenshots").and_then(|x| x.as_bool()) == Some(true) {
                lines.push(t("Hide in screenshots: on").to_string());
            }
            if v.get("hideRecents").and_then(|x| x.as_bool()) == Some(true) {
                lines.push(t("Hide in recent apps: on").to_string());
            }
            if let Some(i) = interval_of(&v) {
                lines.push(f("Check every {a0} minutes", &[("a0", &i)]));
            }
            if let Some(ev) = events_of(&v) {
                let names: Vec<&str> = prefs::EVENTS.iter().filter(|e| ev.iter().any(|x| x == *e)).map(|e| crate::notify::event_label(e).0).collect();
                lines.push(f("Notify about: {a0}", &[("a0", &if names.is_empty() { t("nothing").to_string() } else { names.join(", ") })]));
            }
            if let Some(m) = media_of(&v) {
                lines.push(f("Media limit: {a0} GB", &[("a0", &m)]));
            }
            let list = if lines.is_empty() { t("Nothing: the file has no settings this version knows.").to_string() } else { lines.iter().map(|l| format!("• {l}")).collect::<Vec<_>>().join("\n") };
            let date: String = v.get("createdAt").and_then(|x| x.as_str()).unwrap_or("").chars().take(10).collect();
            let body = f("Saved on {a0}. Your settings are replaced with:\n\n{a1}", &[("a0", &if date.is_empty() { "?".to_string() } else { date }), ("a1", &list)]);
            let w3 = w2.clone();
            widgets::confirm(&w2, t("Restore these settings?"), Some(&body), t("Restore"), false, move || {
                let v = v.clone();
                let (_, saved) = prefs::change(move |p| {
                    // Never turns a privacy switch off, never touches background checks or push being on.
                    p.hide_screenshots = p.hide_screenshots || v.get("hideScreenshots").and_then(|x| x.as_bool()) == Some(true);
                    p.hide_recents = p.hide_recents || v.get("hideRecents").and_then(|x| x.as_bool()) == Some(true);
                    if let Some(i) = interval_of(&v) {
                        p.notify_interval = i;
                    }
                    if let Some(ev) = events_of(&v) {
                        p.notify_events = ev.into_iter().collect();
                    }
                    if let Some(m) = media_of(&v) {
                        p.media_threshold_gb = m;
                    }
                });
                crate::notify::apply();
                // The page behind still shows the choices from before.
                w3.nav().visible_page().map(|p| p.emit_by_name::<()>("showing", &[]));
                if saved {
                    w3.toast(t("Settings restored"));
                }
            });
        });
    }));
    g.root
}

// ---------------------------------------------------------------- servers

/// All saved servers: switch between them, change one, set read-only mode, or remove one.
pub fn open_servers(win: &Window) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let fill: Rc<dyn Fn()> = {
        let (holder, win) = (holder.clone(), win.clone());
        Rc::new(move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            holder.append(&servers_content(&win));
        })
    };
    fill();
    let f2 = fill.clone();
    servers::watch(&holder, move || f2());
    let f3 = fill.clone();
    session::watch_active(&holder, move || f3());
    let (page, _) = widgets::page(t("Servers"), &widgets::scroll(&holder));
    win.push(&page);
}

fn servers_content(win: &Window) -> gtk::Box {
    let body = widgets::column();
    let active = session::active().map(|s| s.id).unwrap_or_default();
    for s in servers::all() {
        let is_active = s.id == active;
        let g = Group::new(Some(&s.name));
        let mut sub = vec![f("Signed in as {a0}", &[("a0", &s.user_id)])];
        if !s.version.is_empty() {
            sub.push(f("Synapse {a0}", &[("a0", &s.version)]));
        }
        sub.push(crate::ui::setup::connection_kind(&s).to_string());
        let r = widgets::row(&s.display_url(), Some(&sub.join("  ·  ")), Some("network-server-symbolic"));
        if is_active {
            let i = gtk::Image::from_icon_name("object-select-symbolic");
            i.add_css_class("accent-text");
            i.set_tooltip_text(Some(t("Active server")));
            r.add_suffix(&i);
        }
        g.add(&r);
        if !is_active {
            let id = s.id.clone();
            g.add(&widgets::button_row(t("Switch to this server"), None, Some("view-refresh-symbolic"), move || session::switch_to(&id)));
        }
        let (id, w) = (s.id.clone(), win.clone());
        g.add(&widgets::switch_row(t("Read-only mode"), Some(t("Hide every action that changes something on this server, and refuse to send one")), Some("view-reveal-symbolic"), s.read_only, move |on| {
            if let Err(e) = servers::update(&id, |s| s.read_only = on) {
                w.toast(&crate::ui::util::humanize(&e));
            }
            session::changed();
        }));
        let (id, w) = (s.id.clone(), win.clone());
        g.add(&widgets::nav_row(t("Change address or sign-in"), None, Some("document-edit-symbolic"), move || crate::ui::setup::open_edit(&w, &id)));
        let (srv, w) = (s.clone(), win.clone());
        let rm = widgets::button_row(t("Remove server"), None, Some("user-trash-symbolic"), move || {
            let (srv2, w2) = (srv.clone(), w.clone());
            widgets::confirm(&w, &f("Remove {a0}?", &[("a0", &srv.name)]), Some(t("SynapseCtrl logs its access token out on the server (so it stops working there too), then forgets this server and deletes the token from the phone. Nothing else changes on the server.")), t("Remove"), true, move || remove_server(&w2, &srv2));
        });
        rm.add_css_class("error-text");
        g.add(&rm);
        body.append(&g.root);
    }
    let g = Group::new(None);
    let w = win.clone();
    g.add(&widgets::nav_row(t("Add server"), None, Some("list-add-symbolic"), move || crate::ui::setup::open_add(&w)));
    body.append(&g.root);
    body
}

/// Logs the server's access token out on the server first, then forgets it here (Sessions.remove).
/// Removing still happens when the server can't be reached.
fn remove_server(win: &Window, s: &servers::Server) {
    let (w, srv) = (win.clone(), s.clone());
    if let Err(e) = servers::can_save() {
        w.toast(&crate::ui::util::humanize(&e));
        return;
    }
    rt::spawn_local(async move {
        let sealed = servers::sealed_now(&srv.id);
        let s2 = srv.clone();
        let logged_out = if sealed {
            false
        } else {
            rt::run(async move {
                match Synapse::new(s2.clone(), Some(servers::secrets(&s2.id))).logout().await {
                    Ok(()) | Err(crate::api::ApiError::Unauthorized(_)) => true,
                    Err(_) => false,
                }
            })
            .await
        };
        if let Err(e) = servers::remove(&srv.id) {
            if logged_out {
                widgets::message(&w, t("Remove server"), &f("{a0} is still listed here because this phone couldn't save the change, but its login has ended on the server. Free some space, then remove it again.", &[("a0", &srv.name)]));
            } else {
                w.toast(&crate::ui::util::humanize(&e));
            }
            return;
        }
        crate::notify::forget_server(&srv.id);
        crate::ui::overview::forget(&srv.id);
        session::changed();
        if !logged_out {
            widgets::message(&w, t("Remove server"), &f("{a0} was removed, but its access token couldn't be logged out on the server. Log it out there yourself (the \"SynapseCtrl (Android)\" device of your admin account).", &[("a0", &srv.name)]).replace("(Android)", "(Linux)"));
        }
    });
}
