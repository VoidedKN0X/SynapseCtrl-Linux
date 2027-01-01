// SPDX-License-Identifier: GPL-3.0-only
//! Notifications (Checker.kt, Notifier.kt, NotifyWorker.kt, Push.kt). Synapse can't send notifications
//! itself, so SynapseCtrl checks every saved server every 15, 30, 60 or 120 minutes while background
//! checks are on (it keeps running with the window closed and starts at login with --background), with
//! reads only: new event reports, health checks that start failing, servers that can't be reached,
//! new users and local media over a limit. Conditions are notified when they start and withdrawn when
//! they end; new reports and users are notified once each.
//!
//! Push through ntfy is only a wake-up call: SynapseCtrl subscribes to its own topic on your ntfy
//! server over HTTP streaming, and whatever posts there makes it check at once, at most once a minute.
//! What the message says is ignored.
//!
//! What the checks remember is sealed per server in data/cache "notify".

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::summary::{self, Severity};
use crate::api::{ApiError, J, Synapse};
use crate::data::servers::{self, Server};
use crate::data::{cache, prefs, refused};
use crate::i18n::{f, p, t};
use crate::rt;

/// Label and summary of a NotifyEvent, for the settings screen.
pub fn event_label(e: &str) -> (&'static str, &'static str) {
    match e {
        "REPORT" => (t("New event reports"), t("Someone on your server reported a message")),
        "HEALTH" => (t("Health check failing"), t("Client or server discovery, federation, large requests or calls (MatrixRTC, LiveKit) stopped working")),
        "UNREACHABLE" => (t("Server unreachable"), t("Two checks in a row couldn't reach Synapse, or its access token or admin access stopped working")),
        "NEW_USER" => (t("New users"), t("Someone signed up with a registration token, or an account was created")),
        _ => (t("Media storage over a limit"), t("Local media grew past the size you set")),
    }
}

/// One notification. `key` ("<serverId>:<what>") identifies it, so it can be replaced or withdrawn.
#[derive(Clone, Debug)]
struct Alert {
    key: String,
    severity: Severity,
    title: String,
    text: String,
    /// Where a tap goes: "overview", "reports", "users", "media".
    open: &'static str,
}

/// What a server looked like at the last check, so only changes are notified.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct CheckState {
    /// Conditions that were true last time (and have been notified).
    pub active: BTreeSet<String>,
    /// Checks in a row that couldn't reach the server (or sign in).
    pub unreachable_count: u32,
    /// Event reports and users at the last check; -1 before the first one, which only records them.
    pub reports_total: i64,
    pub users_total: i64,
    pub last_check_at: i64,
    /// "ok" or "failed".
    pub last_result: String,
}

impl Default for CheckState {
    fn default() -> Self {
        Self { active: BTreeSet::new(), unreachable_count: 0, reports_total: -1, users_total: -1, last_check_at: 0, last_result: String::new() }
    }
}

struct CheckResult {
    post: Vec<Alert>,
    cancel: BTreeSet<String>,
    state: CheckState,
}

/// "Server: title" when more than one server is saved.
fn title(server: &Server, many: bool, text: &str) -> String {
    if many { f("{a0}: {a1}", &[("a0", &server.name), ("a1", &text)]) } else { text.to_string() }
}

/// One background check of one server (Checker.check). Runs on Tokio.
async fn check_server(server: &Server, c: &Synapse, s: &prefs::Prefs, prev: CheckState, many: bool) -> CheckResult {
    let now = crate::fmt::now_ms();
    let token = servers::stored_token(&server.id);
    // Media usage is only added up when its notification is on; nothing else here reads it.
    let summary = match summary::load(c, s.event_on("HEALTH"), s.event_on("MEDIA"), false).await {
        Ok(sm) => sm,
        Err(e) => {
            if matches!(e, ApiError::Unauthorized(_)) {
                refused::remember(&server.id, &token);
            }
            return unreachable(server, s, prev, e, now);
        }
    };
    let mut conditions: Vec<Alert> = vec![];
    let mut events: Vec<Alert> = vec![];

    if s.event_on("HEALTH") {
        let failing = summary.failing_health();
        if !failing.is_empty() {
            let names: Vec<&str> = failing.iter().map(|h| crate::ui::overview::health_title(h.id)).collect();
            conditions.push(Alert { key: format!("{}:health", server.id), severity: Severity::Critical, title: title(server, many, &p("{n} health check failing", "{n} health checks failing", failing.len() as i64, &[])), text: names.join(", "), open: "overview" });
        }
    }
    let limit = s.media_threshold_bytes();
    if s.event_on("MEDIA") && summary.media.map(|m| m.bytes).unwrap_or(0) >= limit {
        let bytes = summary.media.map(|m| m.bytes).unwrap_or(0);
        conditions.push(Alert {
            key: format!("{}:media", server.id),
            severity: Severity::Warning,
            title: title(server, many, &f("Local media at {a0}", &[("a0", &crate::fmt::bytes(bytes))])),
            text: f("Over your limit of {a0}. Clean up old media on the Media tab.", &[("a0", &crate::fmt::bytes(limit))]),
            open: "media",
        });
    }
    if let Some(reports) = summary.reports_total.filter(|r| s.event_on("REPORT") && prev.reports_total >= 0 && *r > prev.reports_total) {
        let n = reports - prev.reports_total;
        events.push(Alert { key: format!("{}:report:{reports}", server.id), severity: Severity::Warning, title: title(server, many, &p("{n} new event report", "{n} new event reports", n, &[])), text: t("Open Reports in SynapseCtrl to look at it.").into(), open: "reports" });
    }
    if let Some(users) = summary.users_total.filter(|u| s.event_on("NEW_USER") && prev.users_total >= 0 && *u > prev.users_total) {
        let n = users - prev.users_total;
        let newest = summary::newest_users(c, n.min(5)).await;
        events.push(Alert {
            key: format!("{}:user:{users}", server.id),
            severity: Severity::Info,
            title: title(server, many, &p("{n} new user", "{n} new users", n, &[])),
            text: if newest.is_empty() { t("A new account was created on your server.").into() } else { newest.join(", ") },
            open: "users",
        });
    }
    let keys: BTreeSet<String> = conditions.iter().map(|a| a.key.clone()).collect();
    let mut post: Vec<Alert> = conditions.into_iter().filter(|a| !prev.active.contains(&a.key)).collect();
    post.extend(events);
    let cancel: BTreeSet<String> = prev.active.difference(&keys).cloned().collect();
    CheckResult {
        post,
        cancel,
        state: CheckState { active: keys, unreachable_count: 0, reports_total: summary.reports_total.unwrap_or(prev.reports_total), users_total: summary.users_total.unwrap_or(prev.users_total), last_check_at: now, last_result: "ok".into() },
    }
}

/// The server didn't answer (or refused the token or admin access): notify after two failed checks in a row.
fn unreachable(server: &Server, s: &prefs::Prefs, prev: CheckState, e: ApiError, now: i64) -> CheckResult {
    // The keyring didn't answer: that says nothing about the server.
    if matches!(e, ApiError::NoKey) {
        return CheckResult { post: vec![], cancel: BTreeSet::new(), state: CheckState { last_check_at: now, last_result: "failed".into(), ..prev } };
    }
    let count = prev.unreachable_count + 1;
    let key = format!("{}:unreachable", server.id);
    let mut active = prev.active.clone();
    active.remove(&key);
    let mut post = vec![];
    if s.event_on("UNREACHABLE") && count >= 2 {
        active.insert(key.clone());
        if !prev.active.contains(&key) {
            let sign_in = matches!(e, ApiError::Unauthorized(_) | ApiError::LoginGone | ApiError::NotAdmin);
            post.push(Alert {
                key: key.clone(),
                severity: Severity::Warning,
                title: if sign_in { f("Can't sign in to {a0}", &[("a0", &server.name)]) } else { f("Can't reach {a0}", &[("a0", &server.name)]) },
                text: crate::ui::util::error_message(&e, &server.host()),
                open: "overview",
            });
        }
    }
    let cancel = if prev.active.contains(&key) && !active.contains(&key) { BTreeSet::from([key]) } else { BTreeSet::new() };
    CheckResult { post, cancel, state: CheckState { active, unreachable_count: count, last_check_at: now, last_result: "failed".into(), ..prev } }
}

// ---------------------------------------------------------------- notes per server

/// The last check of a server (for the settings screen). Any thread.
pub fn last_check(server_id: &str) -> CheckState {
    cache::read_json::<CheckState>("notify", server_id).unwrap_or_default()
}

/// Withdraws every notification about a server and forgets its checker notes (when it's removed).
pub fn forget_server(id: &str) {
    let st = last_check(id);
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        for k in &st.active {
            crate::ntfyctrl::withdraw(&app, k);
        }
    }
    cache::forget_server(id);
}

/// Removes every SynapseCtrl notification and note ("Forgot PIN?").
pub fn forget_all() {
    for s in servers::current() {
        forget_server(&s.id);
    }
    cache::forget_all();
}

/// One check of every saved server (NotifyWorker.doWork). Runs on Tokio. A server whose token is
/// sealed by the app lock is skipped while SynapseCtrl is locked.
async fn run_checks() -> Vec<(Vec<Alert>, BTreeSet<String>)> {
    let list = servers::current();
    let p = prefs::read();
    let many = list.len() > 1;
    let mut out = vec![];
    for s in list {
        if servers::sealed_now(&s.id) {
            continue;
        }
        let r = if refused::is(&s.id, &servers::stored_token(&s.id)) {
            // The server said no to exactly this token, maybe in a process before this one: it isn't sent again.
            unreachable(&s, &p, last_check(&s.id), ApiError::Unauthorized(None), crate::fmt::now_ms())
        } else {
            let c = Synapse::background(&s);
            check_server(&s, &c, &p, last_check(&s.id), many).await
        };
        cache::write_json("notify", &s.id, &r.state);
        out.push((r.post, r.cancel));
    }
    out
}

fn post(app: &adw::Application, a: &Alert) {
    let mut n = crate::ntfyctrl::Note::new(&a.title);
    if !a.text.is_empty() {
        n.set_body(Some(&a.text));
    }
    n.set_priority(match a.severity {
        Severity::Critical => gio::NotificationPriority::High,
        Severity::Warning => gio::NotificationPriority::Normal,
        Severity::Info => gio::NotificationPriority::Low,
    });
    n.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
    n.set_default_action_and_target_value("app.open", Some(&a.open.to_variant()));
    crate::ntfyctrl::send(app, Some(&a.key), &n);
}

// ---------------------------------------------------------------- scheduling

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushState {
    Off,
    Connecting,
    Connected,
    Unavailable,
}

type Watchers = RefCell<Vec<(glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>>;

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
    static TIMER: RefCell<Option<(u32, glib::SourceId)>> = const { RefCell::new(None) };
    static PUSH: RefCell<Option<(String, rt::TaskGuard)>> = const { RefCell::new(None) };
    static PUSH_STATE: Cell<PushState> = const { Cell::new(PushState::Off) };
    static CHECKING: Cell<bool> = const { Cell::new(false) };
    static HELD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    static WATCHERS: Watchers = const { RefCell::new(Vec::new()) };
}

pub fn push_state() -> PushState {
    if crate::ntfyctrl::in_use() {
        // NtfyCtrl holds the stream: its state, in the same words.
        let p = prefs::load();
        if !(p.notify_polling && p.notify_push && !p.push_server.is_empty() && !p.push_topic.is_empty()) {
            return PushState::Off;
        }
        return match crate::ntfyctrl::stream_state(&p.push_server, &p.push_topic).as_deref() {
            Some("connected") => PushState::Connected,
            Some("waiting") | Some("failed") => PushState::Unavailable,
            _ => PushState::Connecting,
        };
    }
    PUSH_STATE.with(|p| p.get())
}

/// Calls `f` when the push state or a check's result changes, while `owner` is alive.
pub fn watch(owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

fn changed() {
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

/// Whether SynapseCtrl keeps running with the window closed (background checks on).
pub fn keeps_running() -> bool {
    let p = prefs::load();
    p.run_in_background && p.notifications_in_use() && !crate::ntfyctrl::in_use()
}

pub fn checking_now() -> bool {
    CHECKING.with(|c| c.get())
}

/// A new random ntfy topic ("up" + 12 letters and digits, as ntfy's own UnifiedPush topics).
pub fn new_topic() -> String {
    use rand::Rng;
    let chars: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".chars().collect();
    let mut r = rand::rngs::OsRng;
    format!("up{}", (0..22).map(|_| chars[r.gen_range(0..chars.len())]).collect::<String>())
}

/// One check now ("Check now", a push, or the timer), even when background checks are off. Checks
/// never overlap.
pub fn check_now() {
    check_now_then(|| {});
}

/// `check_now`, then `done` (also when a check was already running).
fn check_now_then(done: impl FnOnce() + 'static) {
    if CHECKING.with(|c| c.replace(true)) {
        done();
        return;
    }
    changed();
    rt::spawn_local(async move {
        let results = rt::run(run_checks()).await;
        CHECKING.with(|c| c.set(false));
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            for (posts, cancel) in &results {
                for k in cancel {
                    crate::ntfyctrl::withdraw(&app, k);
                }
                for a in posts {
                    post(&app, a);
                }
            }
        }
        changed();
        done();
    });
}

/// NtfyCtrl woke SynapseCtrl: a push on its topic (handled as its own stream did: a check at most
/// once a minute, and only with background checks on) or a due background check.
pub fn on_wake(trigger: crate::ntfyctrl::Trigger, work: crate::ntfyctrl::Work) {
    let p = prefs::reload();
    let go = match trigger {
        crate::ntfyctrl::Trigger::Push { .. } => p.notify_polling && p.notify_push && take_wake(),
        crate::ntfyctrl::Trigger::Check | crate::ntfyctrl::Trigger::CheckKind(_) => true,
    };
    if go {
        check_now_then(move || work.finish());
    }
}

/// What NtfyCtrl does for SynapseCtrl: the push topic and the check interval (as `apply`).
fn registration(p: &prefs::Prefs) -> crate::ntfyctrl::Registration {
    let push = p.notify_polling && p.notify_push && !p.push_server.is_empty() && !p.push_topic.is_empty();
    crate::ntfyctrl::Registration {
        name: "SynapseCtrl",
        enabled: p.notifications_in_use(),
        topics: if push { vec![(p.push_server.clone(), p.push_topic.clone())] } else { vec![] },
        check_every_min: if p.notify_polling { p.notify_interval.max(15) } else { 0 },
        // At login SynapseCtrl checked 20 seconds after it had started.
        first_check_after_s: 20,
        extra_checks: vec![],
        push_min_gap_s: 60,
        resident: false,
        background_args: vec![],
        categories: prefs::EVENTS.iter().map(|e| (e.to_string(), event_label(e).0.to_string(), p.notify_events.contains(*e))).collect(),
        settings_action: String::new(),
    }
}

// ---------------------------------------------------------------- push (Push.kt)

/// A push starts a check at most this often, however often something posts to the address.
const MIN_GAP_MS: i64 = 60_000;

/// Whether this push may start a check: at most one a minute, so a publisher that posts too often (or
/// someone who learned the address) can't keep the phone busy. The clock going back counts as a gap.
fn take_wake() -> bool {
    let now = crate::fmt::now_ms();
    let last = prefs::reload().push_last_wake;
    if last > 0 && last <= now && now - last < MIN_GAP_MS {
        return false;
    }
    prefs::update(|p| p.push_last_wake = now);
    true
}

enum PushEvent {
    Open,
    Message,
    Down,
}

/// Listens on the ntfy topic over HTTP streaming (ntfy's /json endpoint).
fn start_push(server: String, topic: String) {
    let key = format!("{server}/{topic}");
    if PUSH.with(|p| p.borrow().as_ref().map(|(k, _)| k == &key)).unwrap_or(false) {
        return;
    }
    PUSH_STATE.with(|p| p.set(PushState::Connecting));
    let url = format!("{}/{}/json", server.trim_end_matches('/'), topic);
    let guard = rt::forward(
        move || subscribe(url),
        |ev: PushEvent| {
            match ev {
                PushEvent::Open => PUSH_STATE.with(|p| p.set(PushState::Connected)),
                PushEvent::Down => PUSH_STATE.with(|p| p.set(PushState::Unavailable)),
                PushEvent::Message => {
                    PUSH_STATE.with(|p| p.set(PushState::Connected));
                    let p = prefs::reload();
                    // Push only wakes the background checks; with them off there's nothing to run.
                    if p.notify_polling && p.notify_push && take_wake() {
                        check_now();
                    }
                }
            }
            changed();
        },
    );
    PUSH.with(|p| p.replace(Some((key, guard))));
}

/// Reads the ntfy topic and passes its events on, connecting again with a growing pause.
async fn listen(url: &str, tx: &async_channel::Sender<PushEvent>) {
    let client = reqwest::Client::builder()
        .referer(false)
        .use_preconfigured_tls(crate::api::tls::client_config(None))
        .user_agent(crate::api::USER_AGENT)
        .connect_timeout(std::time::Duration::from_secs(15))
        // ntfy sends a keepalive every 45 s.
        .read_timeout(std::time::Duration::from_secs(120))
        .build();
    let Ok(client) = client else { return };
    let mut pause = 5u64;
    loop {
        if let Ok(r) = client.get(url).send().await {
            if r.status().is_success() {
                pause = 5;
                let mut body = r.bytes_stream();
                let mut buf = Vec::new();
                while let Some(Ok(chunk)) = body.next().await {
                    buf.extend_from_slice(&chunk);
                    if buf.len() > 1024 * 1024 {
                        buf.clear();
                    }
                    while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buf.drain(..=i).collect();
                        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
                        let out = match v.s("event").as_deref() {
                            Some("open") => Some(PushEvent::Open),
                            Some("message") => Some(PushEvent::Message),
                            _ => None,
                        };
                        if let Some(o) = out {
                            if tx.send(o).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        }
        if tx.send(PushEvent::Down).await.is_err() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
        pause = (pause * 2).min(300);
    }
}

/// The ntfy subscription as a stream of events; its connection goes when nobody listens any more (turned off, or
/// another address).
fn subscribe(url: String) -> async_channel::Receiver<PushEvent> {
    let (tx, rx) = async_channel::unbounded::<PushEvent>();
    tokio::spawn(async move {
        tokio::select! {
            _ = listen(&url, &tx) => {}
            _ = tx.closed() => {}
        }
    });
    rx
}

/// Posts to the push address, like a cron job would. True when ntfy took it.
pub async fn send_test(endpoint: String) -> bool {
    let client = reqwest::Client::builder().referer(false).use_preconfigured_tls(crate::api::tls::client_config(None)).user_agent(crate::api::USER_AGENT).timeout(std::time::Duration::from_secs(15)).build();
    let Ok(client) = client else { return false };
    client.post(&endpoint).body("check").send().await.map(|r| r.status().is_success()).unwrap_or(false)
}

/// Applies the notification settings: periodic checks, the ntfy subscription, staying alive with the
/// window closed and starting at login.
pub fn apply() {
    let p = prefs::load();
    let Some(app) = APP.with(|a| a.borrow().clone()) else { return };
    if crate::ntfyctrl::in_use() && p.run_in_background {
        // NtfyCtrl listens and keeps the time; SynapseCtrl only checks when it's woken.
        if let Some((_, id)) = TIMER.with(|t| t.borrow_mut().take()) {
            id.remove();
        }
        PUSH.with(|x| x.replace(None));
        PUSH_STATE.with(|x| x.set(PushState::Off));
        HELD.with(|h| h.borrow_mut().take());
        set_autostart(false);
        crate::ntfyctrl::register(&registration(&p));
        changed();
        return;
    }
    crate::ntfyctrl::unregister();
    let want = if p.notify_polling { Some(p.notify_interval.max(15)) } else { None };
    let same = TIMER.with(|t| match t.borrow().as_ref() {
        Some((m, _)) => Some(*m) == want,
        None => want.is_none(),
    });
    if !same {
        if let Some((_, id)) = TIMER.with(|t| t.borrow_mut().take()) {
            id.remove();
        }
        if let Some(m) = want {
            let id = glib::timeout_add_seconds_local(m * 60, || {
                check_now();
                glib::ControlFlow::Continue
            });
            TIMER.with(|t| t.replace(Some((m, id))));
        }
    }
    if p.notify_polling && p.notify_push && !p.push_server.is_empty() && !p.push_topic.is_empty() {
        start_push(p.push_server.clone(), p.push_topic.clone());
    } else {
        PUSH.with(|x| x.replace(None));
        PUSH_STATE.with(|x| x.set(PushState::Off));
    }
    // "Run in the background" off: checks and push only while the window is open; nothing starts
    // SynapseCtrl, and it ends with its window.
    let on = p.notifications_in_use() && p.run_in_background;
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if on && h.is_none() {
            *h = Some(app.hold());
        } else if !on {
            *h = None;
        }
    });
    set_autostart(on);
    changed();
}

fn set_autostart(on: bool) {
    let dir = glib::user_config_dir().join("autostart");
    let file = dir.join("com.vknxworks.SynapseCtrl.Background.desktop");
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    // Written again when it differs (a path that changed, or one with " (deleted)" from an update).
    let exe = installed_exe();
    let _ = std::fs::create_dir_all(&dir);
    let text = format!("[Desktop Entry]\nType=Application\nName=SynapseCtrl (notifications)\nComment=Checks your Synapse servers and tells you when something needs attention\nExec={exe} --background\nIcon=com.vknxworks.SynapseCtrl\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(file, text);
    }
}

/// The path to start SynapseCtrl by (autostart): the running binary's, without the " (deleted)" Linux
/// adds to /proc/self/exe while an update replaces the file; if that file is gone, the installed one in
/// ~/.local/bin, or just the program's name.
fn installed_exe() -> String {
    let exe = std::env::current_exe().ok().map(|p| p.display().to_string()).unwrap_or_default();
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe).to_string();
    let name = std::path::Path::new(&exe).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "synapsectrl".into());
    let local = glib::home_dir().join(".local/bin").join(&name);
    if !exe.is_empty() && std::path::Path::new(&exe).is_file() {
        exe
    } else if local.is_file() {
        local.display().to_string()
    } else {
        name
    }
}

/// Called once at start-up.
pub fn start(app: &adw::Application) {
    APP.with(|a| a.replace(Some(app.clone())));
    apply();
    if prefs::load().notify_polling && !crate::ntfyctrl::in_use() {
        // A first check soon after start (login), so nothing waits for the first interval.
        glib::timeout_add_seconds_local_once(20, check_now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a test server (see api/live_test.rs): the first check only records the counts; new
    /// reports and users are notified once; an unreachable server after two failed checks.
    #[test]
    #[ignore]
    fn live_checker() {
        crate::rt::rt().block_on(async {
            let url = std::env::var("SYNAPSE_TEST_URL").expect("SYNAPSE_TEST_URL");
            let server = Server { id: "test".into(), name: "Test".into(), url, cert_pin: std::env::var("SYNAPSE_TEST_PIN").unwrap_or_default(), ..Default::default() };
            let c = Synapse::new(server.clone(), Some(servers::Secrets { token: std::env::var("SYNAPSE_TEST_TOKEN").unwrap_or_default() }));
            let mut p = prefs::Prefs::default();
            p.notify_events.remove("HEALTH");
            let first = check_server(&server, &c, &p, CheckState::default(), false).await;
            assert!(first.post.is_empty() && first.state.reports_total >= 0 && first.state.last_result == "ok");
            let mut prev = first.state.clone();
            prev.reports_total -= 2;
            prev.users_total -= 1;
            let second = check_server(&server, &c, &p, prev, false).await;
            let keys: Vec<&str> = second.post.iter().map(|a| a.key.as_str()).collect();
            assert!(keys.iter().any(|k| k.contains(":report:")) && keys.iter().any(|k| k.contains(":user:")), "{keys:?}");
            p.notify_events.insert("MEDIA".into());
            p.media_threshold_gb = 5;
            let third = check_server(&server, &c, &p, first.state.clone(), false).await;
            assert!(third.post.iter().any(|a| a.key == "test:media"));
            let fourth = check_server(&server, &c, &p, third.state.clone(), false).await;
            assert!(!fourth.post.iter().any(|a| a.key == "test:media"), "a condition is only notified when it starts");
            let bad = Synapse::new(Server { url: "https://127.0.0.1:1".into(), ..server.clone() }, Some(servers::Secrets { token: "x".into() }));
            let u1 = check_server(&server, &bad, &p, CheckState::default(), false).await;
            assert!(u1.post.is_empty());
            let u2 = check_server(&server, &bad, &p, u1.state, false).await;
            assert!(u2.post.iter().any(|a| a.key == "test:unreachable"));
        });
    }
}
