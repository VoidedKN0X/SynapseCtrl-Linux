// SPDX-License-Identifier: GPL-3.0-only
pub mod backup_whole;
pub mod calm;
pub mod inview;
pub mod room;
pub mod fit;
pub mod fold;
pub mod unreadable;
#[cfg(feature = "testhooks")]
pub mod frametest;
pub mod flat;
pub mod glow;
pub mod blurbar;
pub mod egg;
pub mod home;
pub mod invites;
pub mod cover;
pub mod lock;
pub mod media;
pub mod notice;
pub mod notifications;
pub mod overview;
pub mod parts;
pub mod pull;
pub mod reports;
pub mod rooms;
pub mod settings;
pub mod setup;
pub mod users;
pub mod util;
pub mod hint;
pub mod widgets;
pub mod touchtext;
pub mod stays;
pub mod window;
pub mod you;

use window::Window;

/// Opens what a notification, a .desktop action or SYNAPSECTRL_PAGE points at: a tab name
/// ("overview", "users", "rooms", "media", "reports") or a screen ("user/<id>", "room/<id>",
/// "invites", "invites/new", "settings", …).
pub fn open_target(win: &Window, target: &str) {
    if crate::data::lock::enabled() && !crate::data::lock::is_open() {
        lock::open_after_unlock(target);
        return;
    }
    let (head, rest) = target.split_once('/').map(|(a, b)| (a, Some(b))).unwrap_or((target, None));
    match (head, rest) {
        ("overview" | "users" | "rooms" | "media" | "reports", None) => win.select_tab(head),
        ("you", _) => you::open(win),
        #[cfg(feature = "testhooks")]
        ("toast", _) => win.toast("A message that is long enough to wrap over two lines"),
        ("settings", _) => settings::open(win),
        ("servers", _) => settings::open_servers(win),
        ("notifications", _) => notifications::open(win),
        ("add-server", _) => setup::open_add(win),
        ("edit-server", Some(id)) => setup::open_edit(win, id),
        ("app-lock", _) => lock::pin_request(win, lock::Request::Enable, || {}),
        ("invites", r) => invites::open(win, r == Some("new")),
        ("federation", _) => reports::open_federation(win),
        ("notice", r) => notice::open(win, r.unwrap_or("")),
        ("create-user", _) => users::create::open(win),
        ("user", Some(id)) => users::user::open(win, id),
        ("user-media", Some(id)) => media::open_user(win, id),
        ("user-sessions", Some(id)) => users::sessions::open(win, id),
        ("room", Some(id)) => rooms::room::open(win, id),
        // Testing hooks: open a page and one of its dialogs ("room-purge/<id>", "user-deactivate/<id>").
        #[cfg(feature = "testhooks")]
        ("room-purge" | "room-delete", Some(id)) => rooms::room::open_with(win, id, head.strip_prefix("room-")),
        #[cfg(feature = "testhooks")]
        ("user-deactivate" | "user-redact" | "user-threepids" | "user-password", Some(id)) => users::user::open_with(win, id, head.strip_prefix("user-")),
        ("room-messages", Some(id)) => rooms::messages::open(win, id),
        ("report", Some(id)) => {
            if let Ok(n) = id.parse() {
                reports::open_report(win, n);
            }
        }
        _ => {}
    }
}
pub mod release;
#[cfg(feature = "testhooks")]
pub mod soak;
