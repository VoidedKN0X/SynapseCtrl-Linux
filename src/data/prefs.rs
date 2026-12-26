// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings (AppSettings.kt, NotifySettings.kt): a JSON file in ~/.config/synapsectrl.
//! Nothing secret: tokens live in servers.rs, the lock's keys in lock.rs.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

/// Notification events (NotifyEvent names), in the order they're listed.
pub const EVENTS: [&str; 5] = ["REPORT", "HEALTH", "UNREACHABLE", "NEW_USER", "MEDIA"];
/// The events that are on as soon as background checks are.
pub const DEFAULT_EVENTS: [&str; 4] = ["REPORT", "HEALTH", "UNREACHABLE", "NEW_USER"];
pub const INTERVALS: [u32; 4] = [15, 30, 60, 120];
pub const MEDIA_THRESHOLDS: [u32; 8] = [5, 10, 25, 50, 100, 250, 500, 1000];

fn default_events() -> BTreeSet<String> {
    DEFAULT_EVENTS.iter().map(|s| s.to_string()).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// "system", "light", "dark" or "black".
    pub theme: String,
    /// "Colour from wallpaper" (on by default since Ctrl Island): the tones come from the phone's
    /// accent colour instead of SynapseCtrl's teal. A new key, so the old switch (off by default
    /// before) doesn't carry over, as on Android.
    pub wallpaper_colour: bool,
    /// Solid panels instead of glass.
    pub reduce_transparency: bool,
    /// "Hide in screenshots" (Android FLAG_SECURE). Kept for the settings file; Phosh can't hide windows.
    pub hide_screenshots: bool,
    /// "Hide in recent apps". Kept for the settings file; Phosh can't hide windows.
    pub hide_recents: bool,
    /// The server that's open.
    pub active_server: String,
    /// App lock: ask for the fingerprint or PIN before anything that changes something on a server.
    pub lock_changes: bool,
    /// App lock: "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,
    /// Background checks are on.
    pub notify_polling: bool,
    /// "Run in the background": the app keeps running after its window closes and starts at login
    /// while notifications are on. Off: nothing runs while it's closed.
    pub run_in_background: bool,
    /// Minutes between background checks: 15, 30, 60 or 120.
    pub notify_interval: u32,
    /// Check at once when something posts to SynapseCtrl's ntfy push address.
    pub notify_push: bool,
    /// NotifyEvent names that are switched on.
    pub notify_events: BTreeSet<String>,
    /// Local media above this many gigabytes counts as over the limit (Overview and notifications).
    pub media_threshold_gb: u32,
    /// Your ntfy server, e.g. https://ntfy.example.com.
    pub push_server: String,
    /// The topic SynapseCtrl listens on ("up" + random letters, as ntfy's UnifiedPush topics).
    pub push_topic: String,
    /// When a push last started a check (Unix ms), so pushes start one at most once a minute.
    pub push_last_wake: i64,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
            hide_screenshots: false,
            hide_recents: false,
            active_server: String::new(),
            lock_changes: false,
            lock_timeout: "IMMEDIATELY".into(),
            notify_polling: false,
            run_in_background: true,
            notify_interval: 15,
            notify_push: false,
            notify_events: default_events(),
            media_threshold_gb: 50,
            push_server: String::new(),
            push_topic: String::new(),
            push_last_wake: 0,
        }
    }
}

impl Prefs {
    /// Seconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }
    /// The push address to post to: <server>/<topic>?up=1 (as ntfy hands out for UnifiedPush).
    pub fn push_endpoint(&self) -> Option<String> {
        if self.push_server.is_empty() || self.push_topic.is_empty() {
            return None;
        }
        Some(format!("{}/{}?up=1", self.push_server.trim_end_matches('/'), self.push_topic))
    }
    pub fn event_on(&self, e: &str) -> bool {
        self.notify_events.contains(e)
    }
    /// Local media limit in bytes.
    pub fn media_threshold_bytes(&self) -> i64 {
        self.media_threshold_gb as i64 * 1_000_000_000
    }
    /// SynapseCtrl keeps running in the background (background checks on).
    pub fn notifications_in_use(&self) -> bool {
        self.notify_polling
    }
    fn clamp(mut self) -> Self {
        if !INTERVALS.contains(&self.notify_interval) {
            self.notify_interval = 15;
        }
        if !MEDIA_THRESHOLDS.contains(&self.media_threshold_gb) {
            self.media_threshold_gb = 50;
        }
        self.notify_events.retain(|e| EVENTS.contains(&e.as_str()));
        self
    }
}

pub fn dir() -> PathBuf {
    // The unit tests have a folder of their own, on any machine.
    #[cfg(test)]
    let base = std::env::temp_dir().join(format!("synapsectrl-tests-{}", std::process::id()));
    #[cfg(not(test))]
    let base = gtk::glib::user_config_dir();
    base.join("synapsectrl")
}

/// The background checks' notes and the large-request results (Android's noBackupFilesDir).
pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join("synapsectrl")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

/// The settings as they are now, one copy for all threads: a thread with an old copy of its own would write that whole
/// over what was changed since (a protection that was turned on, for example).
static CACHE: Mutex<Option<Prefs>> = Mutex::new(None);
/// One change at a time.
static CHANGING: Mutex<()> = Mutex::new(());

fn cache() -> MutexGuard<'static, Option<Prefs>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn(&Prefs)>)>> = const { RefCell::new(Vec::new()) };
}

/// The settings (any thread may call it).
pub fn load() -> Prefs {
    if let Some(p) = cache().clone() {
        return p;
    }
    let p = read();
    // (Changed while it was read: that counts.)
    cache().get_or_insert(p).clone()
}

/// Reads the file again (the background process and the window share it).
pub fn reload() -> Prefs {
    let _one = CHANGING.lock();
    *cache() = None;
    load()
}

/// Reads the file directly, without any cache (Tokio threads).
pub fn read() -> Prefs {
    read_from(&path(), super::lock::enabled())
}

/// Settings that are back at their start don't take a protection off: with the app lock on, a damaged file asks for
/// "Confirm changes" until you change it.
fn read_from(path: &std::path::Path, lock_on: bool) -> Prefs {
    let (mut p, state) = crate::intact::load_checked::<Prefs>(path);
    p.lock_changes |= lock_on && state.suspect();
    p.clamp()
}

/// False: it couldn't be written (which is said, saved.rs); the change then lasts until the app stops.
fn write(p: &Prefs) -> bool {
    let ok = crate::saved::json(p, |b| crate::intact::write(&path(), b));
    *cache() = Some(p.clone());
    ok
}

fn tell_watchers(p: &Prefs) {
    let list: Vec<_> = WATCHERS
        .try_with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
            w.iter().filter_map(|(_, f)| f.upgrade()).collect()
        })
        .unwrap_or_default();
    for f in list {
        f(p);
    }
}

/// Changes the settings with `f` and saves them.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    change(f).0
}

/// As [update], and whether it was saved.
pub fn change(f: impl FnOnce(&mut Prefs)) -> (Prefs, bool) {
    let one = CHANGING.lock();
    let mut p = load();
    f(&mut p);
    let ok = write(&p);
    // (Before the watchers: they may change something themselves.)
    drop(one);
    tell_watchers(&p);
    (p, ok)
}

/// Calls `f` after every change while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn(&Prefs) + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, std::rc::Rc::new(f)))));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that has read the settings before a change doesn't bring the old ones back with a change of its own.
    #[test]
    fn a_change_on_another_thread_keeps_what_was_changed_since() {
        assert!(path().starts_with(std::env::temp_dir()), "only in a test folder");
        // (Open to the tests that aren't root.)
        std::fs::create_dir_all(dir()).unwrap();
        update(|p| p.reduce_transparency = false);
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (ready, is_ready) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            assert!(!load().reduce_transparency);
            ready.send(()).unwrap();
            wait.recv().unwrap();
            assert!(load().reduce_transparency);
            update(|p| p.theme = "BLACK".into());
        });
        is_ready.recv().unwrap();
        update(|p| p.reduce_transparency = true);
        go.send(()).unwrap();
        other.join().unwrap();
        for p in [load(), crate::intact::load::<Prefs>(&path())] {
            assert!(p.reduce_transparency && p.theme == "BLACK");
        }
    }

    #[test]
    fn damaged_settings_keep_confirm_changes_on_while_the_lock_is() {
        let d = std::env::temp_dir().join(format!("synapsectrl-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("settings.json");
        let read = |json: &str, lock_on| {
            std::fs::write(&f, json).unwrap();
            read_from(&f, lock_on).lock_changes
        };
        for damaged in ["", "{\"lock_changes\": tr", r#"{"lock_changes":"no","theme":"dark"}"#, r#"{"theme":5}"#] {
            assert!(read(damaged, true), "{damaged}");
            assert!(!read(damaged, false), "{damaged}");
        }
        assert!(!read(r#"{"lock_changes":false}"#, true) && !read("{}", true) && read(r#"{"lock_changes":true}"#, true));
        // Turned off again: that is a good file.
        std::fs::write(&f, serde_json::to_vec(&Prefs { lock_changes: false, ..read_from(&f, true) }).unwrap()).unwrap();
        assert!(!read_from(&f, true).lock_changes);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
