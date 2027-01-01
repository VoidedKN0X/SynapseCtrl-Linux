// SPDX-License-Identifier: GPL-3.0-only
//! One user (UserScreen.kt, UserExtras.kt): profile with e-mail and phone, devices, rooms, media and
//! rate limit, and what can be done to the account: reset password, server admin, shadow-ban,
//! suspend, lock, server notice, quarantine all media, redact all messages and deactivate.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::admin::{AdminDevice, AdminUser, LimitEdit, RateLimit, Threepid, UserMediaStat, limit_edit, localpart};
use crate::api::{ApiError, Synapse};
use crate::data::session;
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::parts::{self, Busy};
use crate::ui::users::threepid;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

struct Info {
    user: AdminUser,
    devices: Option<Vec<AdminDevice>>,
    rooms: Option<Vec<String>>,
    /// (None inside: nothing uploaded.)
    media: Option<Option<UserMediaStat>>,
    rate: Option<RateLimit>,
}

struct Ctx {
    win: Window,
    id: String,
    holder: gtk::Box,
    busy: Busy,
    info: RefCell<Option<Rc<Info>>>,
    title: RefCell<Option<adw::NavigationPage>>,
    /// A dialog to open once loaded (testing hooks: "deactivate", "redact", "threepids").
    then: RefCell<Option<String>>,
}

pub fn open(win: &Window, user_id: &str) {
    open_with(win, user_id, None);
}

/// Opens the user and then one of the account dialogs (for checking screens on a device).
pub fn open_with(win: &Window, user_id: &str, then: Option<&str>) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let ctx = Rc::new(Ctx { win: win.clone(), id: user_id.to_string(), holder: holder.clone(), busy: Busy::default(), info: RefCell::new(None), title: RefCell::new(None), then: RefCell::new(then.map(str::to_string)) });
    let (page, _) = widgets::page(t("User"), &widgets::scroll(&holder));
    ctx.title.replace(Some(page.clone()));
    win.push(&page);
    load(&ctx);
    // Easter egg: open @neo and the screen briefly turns into the Matrix.
    if localpart(user_id).eq_ignore_ascii_case("neo") {
        crate::ui::egg::matrix(t("Wake up, Neo… 🐇"));
    }
}

fn load(ctx: &Rc<Ctx>) {
    if ctx.info.borrow().is_none() {
        widgets::take_out(&ctx.holder);
        ctx.holder.append(&widgets::loading());
    }
    let Some(c) = session::client() else { return };
    let (id, ctx) = (ctx.id.clone(), ctx.clone());
    rt::spawn_local(async move {
        let r = rt::run(async move {
            let (user, devices, rooms, media, rate) = tokio::join!(c.user(&id), c.devices(&id), c.joined_rooms(&id), c.user_media_stat(&id), c.rate_limit(&id));
            Ok::<_, ApiError>(Info { user: user?, devices: devices.ok().map(|d| d.0), rooms: rooms.ok(), media: media.ok(), rate: rate.ok() })
        })
        .await;
        widgets::take_out(&ctx.holder);
        match r {
            Ok(info) => {
                let info = Rc::new(info);
                let p = ctx.title.borrow().clone();
                if let Some(p) = &p {
                    p.set_title(&info.user.label());
                }
                ctx.info.replace(Some(info.clone()));
                ctx.holder.append(&content(&ctx, &info));
                match ctx.then.take().as_deref() {
                    Some("deactivate") => deactivate_dialog(&ctx, &info.user),
                    Some("redact") => redact_dialog(&ctx, &info),
                    Some("threepids") => threepids_dialog(&ctx, &info.user),
                    Some("password") => reset_password_dialog(&ctx),
                    _ => {}
                }
            }
            Err(e) => {
                let c2 = ctx.clone();
                ctx.holder.append(&parts::error_block(&anyhow::Error::new(e), move || load(&c2)));
            }
        }
    });
}

/// Runs a change, then reloads the page (and the user list when it's shown again).
fn change<T: Send + 'static>(ctx: &Rc<Ctx>, success: &str, fut: impl std::future::Future<Output = Result<T, ApiError>> + Send + 'static) {
    let c2 = ctx.clone();
    parts::run(&ctx.win, &ctx.busy, Some(success.to_string()), fut, move |_| {
        crate::ui::users::mark_dirty();
        load(&c2);
    });
}

fn client() -> Option<Synapse> {
    session::client()
}

fn content(ctx: &Rc<Ctx>, i: &Rc<Info>) -> gtk::Box {
    let body = widgets::column();
    let u = &i.user;
    let server = session::active();
    let read_only = server.as_ref().is_none_or(|s| s.read_only);
    let is_me = server.as_ref().is_some_and(|s| s.user_id == u.name);
    let editable = !read_only && !u.deactivated;

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.set_margin_start(18);
    head.set_margin_end(18);
    head.set_margin_top(8);
    head.set_margin_bottom(8);
    head.append(&parts::avatar(u.avatar_url.as_deref(), &u.label(), 64));
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_valign(gtk::Align::Center);
    col.append(&gtk::Label::builder().label(u.label()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-2"]).build());
    col.append(&gtk::Label::builder().label(&u.name).attributes(&parts::no_hyphens()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["mono", "dim-label"]).build());
    let tags = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(6).row_spacing(4).max_children_per_line(6).build();
    for tg in crate::ui::users::tags(u, true) {
        tags.append(&tg);
    }
    col.append(&tags);
    head.append(&col);
    body.append(&head);
    if is_me {
        let l = widgets::text(t("This is the account SynapseCtrl is signed in with, so admin rights, bans, locking and deactivation aren't offered here."), &["caption", "dim-label"]);
        l.set_margin_start(20);
        l.set_margin_end(20);
        body.append(&l);
    }

    // --- Profile
    let g = Group::new(Some(t("Profile")));
    let dn = u.displayname.clone().unwrap_or_else(|| t("Not set").into());
    if editable {
        let c2 = ctx.clone();
        let cur = u.displayname.clone().unwrap_or_default();
        g.add(&widgets::nav_row(t("Display name"), Some(&dn), Some("contact-new-symbolic"), move || display_name_dialog(&c2, &cur)));
    } else {
        g.add(&widgets::row(t("Display name"), Some(&dn), Some("contact-new-symbolic")));
    }
    if u.created_ms() > 0 {
        g.add(&widgets::row(t("Created"), Some(&fmt::date_time(u.created_ms())), Some("appointment-soon-symbolic")));
    }
    let seen = u.last_seen_ts.map(|s| format!("{} · {}", fmt::relative(s), fmt::date_time(s))).unwrap_or_else(|| t("Never seen").into());
    g.add(&widgets::row(t("Last seen"), Some(&seen), Some("appointment-soon-symbolic")));
    let addrs: Vec<String> = u.threepids.iter().map(|t| t.address.clone()).collect();
    let addr_text = if addrs.is_empty() { t("None").to_string() } else { addrs.join("\n") };
    if editable {
        let (c2, i2) = (ctx.clone(), i.clone());
        g.add(&widgets::nav_row(t("E-mail and phone"), Some(&addr_text), Some("mail-unread-symbolic"), move || threepids_dialog(&c2, &i2.user)));
    } else {
        g.add(&widgets::row(t("E-mail and phone"), Some(&addr_text), Some("mail-unread-symbolic")));
    }
    if let Some(ut) = &u.user_type {
        g.add(&widgets::row(t("User type"), Some(ut), None));
    }
    if let Some(a) = &u.appservice_id {
        g.add(&widgets::row(t("Application service"), Some(a), None));
    }
    body.append(&g.root);

    // --- Devices
    let g = Group::new(Some(&f("Devices ({a0})", &[("a0", &i.devices.as_ref().map_or("–".to_string(), |d| d.len().to_string()))])));
    match &i.devices {
        None => g.add(&widgets::row(t("Couldn't load"), None, None)),
        Some(devs) => {
            let mut devs = devs.clone();
            devs.sort_by(|a, b| b.last_seen_ts.unwrap_or(0).cmp(&a.last_seen_ts.unwrap_or(0)));
            for d in devs {
                let mut parts_l = vec![d.device_id.clone()];
                if let Some(s) = d.last_seen_ts {
                    parts_l.push(f("seen {a0}", &[("a0", &fmt::relative(s))]));
                }
                if let Some(ip) = &d.last_seen_ip {
                    parts_l.push(ip.clone());
                }
                let title = d.display_name.clone().unwrap_or_else(|| d.device_id.clone());
                if read_only {
                    g.add(&widgets::row(&title, Some(&parts_l.join(" · ")), Some("phone-symbolic")));
                } else {
                    let (c2, d2) = (ctx.clone(), d.clone());
                    g.add(&widgets::button_row(&title, Some(&parts_l.join(" · ")), Some("phone-symbolic"), move || logout_device(&c2, &d2)));
                }
            }
        }
    }
    let (w, id) = (ctx.win.clone(), ctx.id.clone());
    g.add(&widgets::nav_row(t("Sessions and push"), Some(t("Where this account connected from, and where its notifications go")), Some("network-workgroup-symbolic"), move || crate::ui::users::sessions::open(&w, &id)));
    if !read_only && i.devices.as_ref().is_some_and(|d| !d.is_empty()) {
        let (c2, n) = (ctx.clone(), i.devices.as_ref().map(|d| d.len()).unwrap_or(0));
        let label = u.label();
        let r = widgets::button_row(t("Log out all devices"), None, Some("system-log-out-symbolic"), move || {
            let c3 = c2.clone();
            widgets::confirm(&c2.win, &f("Log {a0} out everywhere?", &[("a0", &label)]), Some(&f("All {a0} devices are logged out and their access tokens stop working. Their end-to-end encryption keys on those devices are lost unless they set up key backup.", &[("a0", &n)])), t("Log out all devices"), true, move || {
                let Some(c) = client() else { return };
                let id = c3.id.clone();
                change(&c3, t("Logged out"), async move {
                    let ids = c.devices(&id).await?.0.into_iter().map(|d| d.device_id).collect();
                    c.delete_devices(&id, ids).await
                });
            });
        });
        parts::danger(&r);
        g.add(&r);
    }
    body.append(&g.root);

    // --- Rooms and media
    let g = Group::new(Some(t("Rooms and media")));
    let rooms = i.rooms.clone().unwrap_or_default();
    let first: String = rooms.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let title = if i.rooms.is_some() { f("{a0} joined rooms", &[("a0", &rooms.len())]) } else { t("Couldn't load").into() };
    g.add(&widgets::row(&title, if first.is_empty() { None } else { Some(&first) }, Some("chat-message-new-symbolic")));
    for r in rooms.iter().take(25) {
        let (w, r2) = (ctx.win.clone(), r.clone());
        let row = widgets::nav_row(r, None, None, move || crate::ui::rooms::room::open(&w, &r2));
        row.add_css_class("mono-subtitle");
        g.add(&row);
    }
    let media = match &i.media {
        Some(Some(m)) => f("{a0} files · {a1}", &[("a0", &m.media_count), ("a1", &fmt::bytes(m.media_length))]),
        Some(None) => t("No uploaded media").into(),
        None => t("Couldn't load").into(),
    };
    let (w, id) = (ctx.win.clone(), ctx.id.clone());
    g.add(&widgets::nav_row(t("Uploaded media"), Some(&media), Some("folder-pictures-symbolic"), move || crate::ui::media::open_user(&w, &id)));
    body.append(&g.root);

    // --- Rate limit
    let g = Group::new(Some(t("Rate limit"))).with_footer(t("An override replaces the server's message rate limit for this user only. 0 messages per second turns every limit off for them, for bots and bridges."));
    let rl = match &i.rate {
        None => t("Couldn't load").to_string(),
        Some(r) if !r.is_set() => t("Server default").into(),
        Some(r) if r.is_off() => t("No rate limit").into(),
        Some(r) => f("{a0} messages per second, bursts of {a1}", &[("a0", &r.messages_per_second.unwrap_or(0)), ("a1", &r.burst_count.unwrap_or(0))]),
    };
    // (What couldn't be loaded can't be changed either: the window wouldn't know what there is.)
    if let (false, Some(cur)) = (read_only, i.rate.clone()) {
        let c2 = ctx.clone();
        g.add(&widgets::nav_row(t("Rate limit"), Some(&rl), Some("power-profile-performance-symbolic"), move || rate_limit_dialog(&c2, cur.clone())));
    } else {
        g.add(&widgets::row(t("Rate limit"), Some(&rl), Some("power-profile-performance-symbolic")));
    }
    body.append(&g.root);

    // --- Actions
    if !read_only && !u.deactivated {
        let g = Group::new(Some(t("Account")));
        let c2 = ctx.clone();
        g.add(&widgets::button_row(t("Reset password"), Some(t("Set a new password for this user")), Some("dialog-password-symbolic"), move || reset_password_dialog(&c2)));
        if !is_me {
            g.add(&confirm_switch(ctx, t("Server admin"), t("Full access to the admin API and everything on the server"), "security-high-symbolic", u.admin, Toggle::Admin));
            g.add(&confirm_switch(ctx, t("Shadow-ban"), t("Their messages quietly stop reaching anyone, without them knowing"), "view-conceal-symbolic", u.shadow_banned, Toggle::ShadowBan));
            g.add(&confirm_switch(ctx, t("Suspend"), t("Can read, but can't send, join, invite or change their profile"), "media-playback-pause-symbolic", u.suspended, Toggle::Suspend));
            g.add(&confirm_switch(ctx, t("Lock account"), t("Can't use the account until it's unlocked"), if u.locked { "changes-prevent-symbolic" } else { "changes-allow-symbolic" }, u.locked, Toggle::Lock));
        }
        let (w, id) = (ctx.win.clone(), ctx.id.clone());
        g.add(&widgets::nav_row(t("Send server notice"), Some(t("A message from the server to this user")), Some("mail-send-symbolic"), move || crate::ui::notice::open(&w, &id)));
        let (c2, label) = (ctx.clone(), u.label());
        g.add(&widgets::button_row(t("Quarantine all their media"), Some(t("Every file they uploaded stops being served")), Some("action-unavailable-symbolic"), move || {
            let c3 = c2.clone();
            widgets::confirm(&c2.win, &f("Quarantine all media of {a0}?", &[("a0", &label)]), Some(t("Every file this user uploaded to your server stops being served to anyone. The files stay on disk, and you can lift the quarantine per file later.")), t("Quarantine"), true, move || {
                let Some(c) = client() else { return };
                let (id, c4) = (c3.id.clone(), c3.clone());
                parts::run(&c3.win, &c3.busy, None, async move { c.quarantine_user_media(&id).await }, move |n| {
                    c4.win.toast(&f("{a0} files quarantined", &[("a0", &n)]));
                    load(&c4);
                });
            });
        }));
        if !is_me {
            let (c2, i2) = (ctx.clone(), i.clone());
            let r = widgets::button_row(t("Redact all messages"), Some(t("Removes the content of everything this account sent")), Some("edit-clear-all-symbolic"), move || redact_dialog(&c2, &i2));
            parts::danger(&r);
            g.add(&r);
        }
        body.append(&g.root);
        if !is_me {
            let g = Group::new(None).with_footer(t("Deactivating can't be undone: the user is logged out everywhere, removed from every room, and their password, devices, encryption keys and email addresses are deleted."));
            let (c2, u2) = (ctx.clone(), u.clone());
            let r = widgets::button_row(t("Deactivate"), Some(t("Close this account for good")), Some("system-shutdown-symbolic"), move || deactivate_dialog(&c2, &u2));
            parts::danger(&r);
            g.add(&r);
            body.append(&g.root);
        }
    } else if !read_only && u.deactivated {
        let g = Group::new(None).with_footer(t("SynapseCtrl doesn't reactivate accounts: a reactivated account has no password or rooms, so it's cleaner to create a new one."));
        g.add(&widgets::row(t("This account is deactivated"), Some(t("It can't sign in, and it isn't in any rooms")), Some("action-unavailable-symbolic")));
        body.append(&g.root);
    }
    body
}

#[derive(Clone, Copy)]
enum Toggle {
    Admin,
    ShadowBan,
    Suspend,
    Lock,
}

/// A switch that asks first: flipping it shows the confirmation, and the switch only changes once the
/// change went through (the page reloads).
fn confirm_switch(ctx: &Rc<Ctx>, title: &str, sub: &str, icon: &str, active: bool, kind: Toggle) -> adw::SwitchRow {
    let c2 = ctx.clone();
    widgets::asking_row(title, Some(sub), Some(icon), active, move |on| {
        let Some(info) = c2.info.borrow().clone() else { return };
        let label = info.user.label();
        let (title, body, confirm, danger, success) = match (kind, on) {
            (Toggle::Admin, true) => (f("Make {a0} a server admin?", &[("a0", &label)]), t("They get full access to the admin API: every user, room and setting on the server, like you have."), t("Make admin"), true, t("Saved")),
            (Toggle::Admin, false) => (f("Remove admin rights from {a0}?", &[("a0", &label)]), t("They lose access to the admin API. Their account and rooms stay as they are."), t("Remove admin"), false, t("Saved")),
            (Toggle::ShadowBan, true) => (f("Shadow-ban {a0}?", &[("a0", &label)]), t("Their requests still seem to work, but what they send no longer reaches rooms or other users. Use it as a last resort: their apps can behave strangely, and kicking or banning from rooms is usually better."), t("Shadow-ban"), true, t("Saved")),
            (Toggle::ShadowBan, false) => (f("Lift the shadow-ban on {a0}?", &[("a0", &label)]), t("What they send reaches rooms and people again."), t("Lift shadow-ban"), false, t("Saved")),
            (Toggle::Suspend, true) => (f("Suspend {a0}?", &[("a0", &label)]), t("They can still sign in and read, but can't send messages, join or knock on rooms, invite people, change their profile or redact other people's messages. You can lift it again."), t("Suspend"), true, t("Saved")),
            (Toggle::Suspend, false) => (f("Lift the suspension of {a0}?", &[("a0", &label)]), t("They can send, join and invite again."), t("Lift suspension"), false, t("Saved")),
            (Toggle::Lock, true) => (f("Lock {a0}?", &[("a0", &label)]), t("Their sessions stop working until you unlock the account. Nothing is deleted."), t("Lock account"), true, t("Saved")),
            (Toggle::Lock, false) => (f("Unlock {a0}?", &[("a0", &label)]), t("They can use their account again."), t("Unlock"), false, t("Saved")),
        };
        let c3 = c2.clone();
        widgets::confirm(&c2.win, &title, Some(body), confirm, danger, move || {
            let Some(c) = client() else { return };
            let id = c3.id.clone();
            change(&c3, success, async move {
                match kind {
                    Toggle::Admin => c.set_admin(&id, on).await,
                    Toggle::ShadowBan => c.set_shadow_banned(&id, on).await,
                    Toggle::Suspend => c.set_suspended(&id, on).await,
                    Toggle::Lock => c.set_locked(&id, on).await,
                }
            });
        });
    })
}

fn logout_device(ctx: &Rc<Ctx>, d: &AdminDevice) {
    let c2 = ctx.clone();
    let dev = d.device_id.clone();
    widgets::confirm(&ctx.win, &f("Log out {a0}?", &[("a0", &d.display_name.clone().unwrap_or_else(|| d.device_id.clone()))]), Some(&f("Device {a0} is logged out and its access token stops working.", &[("a0", &d.device_id)])), t("Log out"), true, move || {
        let Some(c) = client() else { return };
        let (id, dev) = (c2.id.clone(), dev.clone());
        change(&c2, t("Logged out"), async move { c.delete_device(&id, &dev).await });
    });
}

fn display_name_dialog(ctx: &Rc<Ctx>, current: &str) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let e = gtk::Entry::builder().text(current).build();
    b.append(&e);
    let d = parts::form_dialog(&ctx.win, t("Display name"), Some(t("Leave empty to remove the display name.")), &b, t("Save"), false);
    // Unchanged there is nothing to send: a name that isn't set would go back as an empty one.
    d.set_response_enabled("ok", false);
    let (d2, was) = (d.clone(), current.trim().to_string());
    e.connect_changed(move |e| d2.set_response_enabled("ok", e.text().trim() != was));
    let c2 = ctx.clone();
    d.connect_response(Some("ok"), move |_, _| {
        let Some(c) = client() else { return };
        let (id, name) = (c2.id.clone(), e.text().trim().to_string());
        change(&c2, t("Saved"), async move { c.set_display_name(&id, &name).await });
    });
    d.present(Some(ctx.win.widget()));
}

fn reset_password_dialog(ctx: &Rc<Ctx>) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let e = gtk::Entry::builder().text(parts::strong_password()).css_classes(["mono"]).build();
    b.append(&e);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let gen_b = gtk::Button::builder().label(t("Generate")).css_classes(["flat"]).build();
    let copy = gtk::Button::builder().label(t("Copy")).css_classes(["flat"]).build();
    buttons.append(&gen_b);
    buttons.append(&copy);
    b.append(&buttons);
    let (cb, logout) = parts::check(t("Log out all their devices"), None, true);
    b.append(&cb);
    let d = parts::form_dialog(&ctx.win, t("Reset password"), Some(&f("Set a new password for {a0}. Give it to them yourself; Synapse doesn't send it anywhere.", &[("a0", &ctx.id)])), &b, t("Reset password"), false);
    {
        let e = e.clone();
        gen_b.connect_clicked(move |_| e.set_text(&parts::strong_password()));
    }
    {
        let (e, w) = (e.clone(), ctx.win.clone());
        copy.connect_clicked(move |_| widgets::copy_secret(&w, &e.text()));
    }
    {
        let d2 = d.clone();
        e.connect_changed(move |e| d2.set_response_enabled("ok", e.text().chars().count() >= 8));
    }
    let c2 = ctx.clone();
    d.connect_response(Some("ok"), move |_, _| {
        let Some(c) = client() else { return };
        let (id, pw, lo) = (c2.id.clone(), e.text().to_string(), logout.is_active());
        change(&c2, t("Password changed"), async move { c.reset_password(&id, &pw, lo).await });
    });
    d.present(Some(ctx.win.widget()));
}

/// The override of Synapse's message limit for this user. Without one both fields are empty, and nothing is
/// sent that wasn't typed: a 0 per second isn't "not set", it turns every limit off for the user.
fn rate_limit_dialog(ctx: &Rc<Ctx>, now: RateLimit) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let shown = |n: Option<i64>| n.map(|n| n.to_string()).unwrap_or_default();
    let (f1, mps) = parts::field(t("Messages per second"), &shown(now.messages_per_second));
    let (f2, burst) = parts::field(t("Burst count"), &shown(now.burst_count));
    mps.set_input_purpose(gtk::InputPurpose::Digits);
    burst.set_input_purpose(gtk::InputPurpose::Digits);
    b.append(&f1);
    b.append(&f2);
    let hint = widgets::text("", &["caption", "error-text"]);
    b.append(&hint);
    let mut body = t("How many actions per second this user may do, and how many in a burst before the limit applies. 0 per second means no limit at all.").to_string();
    if !now.is_set() {
        body = format!("{}\n\n{body}", t("The server's own limit applies to this user now. It stays that way unless you fill in both fields."));
    }
    let d = parts::form_dialog(&ctx.win, t("Rate limit"), Some(&body), &b, t("Save"), false);
    if now.is_set() {
        let reset = gtk::Button::builder().label(t("Back to the server default")).css_classes(["flat"]).halign(gtk::Align::Start).build();
        let (c2, d2) = (ctx.clone(), d.clone());
        reset.connect_clicked(move |_| {
            d2.close();
            let Some(c) = client() else { return };
            let id = c2.id.clone();
            change(&c2, t("Saved"), async move { c.clear_rate_limit(&id).await });
        });
        b.append(&reset);
    }
    let check = {
        let (d, mps, burst, hint, now) = (d.clone(), mps.clone(), burst.clone(), hint.clone(), now.clone());
        move || {
            let e = limit_edit(&now, &mps.text(), &burst.text());
            let (m, b) = match e {
                LimitEdit::Wrong(m, b) => (m, b),
                LimitEdit::Blocks => (true, false),
                _ => (true, true),
            };
            parts::mark(&mps, m);
            parts::mark(&burst, b);
            hint.set_label(match e {
                LimitEdit::Half => t("Fill in both fields."),
                LimitEdit::Blocks => t("With a burst of 0 this user couldn't send anything."),
                LimitEdit::Wrong(..) => t("Only whole numbers, 0 or more."),
                _ => "",
            });
            hint.set_visible(!hint.label().is_empty());
            d.set_response_enabled("ok", matches!(e, LimitEdit::Off | LimitEdit::Set(..)));
        }
    };
    check();
    for e in [&mps, &burst] {
        let c = check.clone();
        e.connect_changed(move |_| c());
    }
    let c2 = ctx.clone();
    d.connect_response(Some("ok"), move |_, _| {
        let send = {
            let c2 = c2.clone();
            move |m: i64, b: i64| {
                let Some(c) = client() else { return };
                let id = c2.id.clone();
                change(&c2, t("Saved"), async move { c.set_rate_limit(&id, m, b).await });
            }
        };
        match limit_edit(&now, &mps.text(), &burst.text()) {
            LimitEdit::Set(m, b) => send(m, b),
            LimitEdit::Off => widgets::confirm(&c2.win, &f("No rate limit for {a0}?", &[("a0", &c2.id)]), Some(t("Synapse then applies none of its limits to this user: they can send as much and as fast as they want. Meant for bots and bridges.")), t("No limit"), true, move || send(0, 0)),
            _ => {}
        }
    });
    d.present(Some(ctx.win.widget()));
}

fn deactivate_dialog(ctx: &Rc<Ctx>, u: &AdminUser) {
    let (cb, erase) = parts::check(t("Also erase (GDPR)"), Some(t("Also removes their display name, avatar and profile, and marks them erased: their messages stay visible to people who were in the room, but are hidden from anyone who joins later.")), false);
    let c2 = ctx.clone();
    let e2 = erase.clone();
    let d = parts::typed_confirm(&ctx.win, &f("Deactivate {a0}?", &[("a0", &u.label())]), t("They're logged out everywhere and removed from every room. Their password, devices, encryption keys, email addresses and account data are deleted. Their messages and uploaded media stay."), &u.name, t("Deactivate"), Some(cb.upcast()), None, move || {
        let Some(c) = client() else { return };
        let (id, er) = (c2.id.clone(), e2.is_active());
        change(&c2, t("Account deactivated"), async move { c.deactivate(&id, er).await });
    });
    erase.connect_toggled(move |c| d.set_response_label("ok", if c.is_active() { t("Deactivate and erase") } else { t("Deactivate") }));
}

fn redact_dialog(ctx: &Rc<Ctx>, i: &Rc<Info>) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let (f1, reason) = parts::field(t("Reason (optional, public)"), "");
    let (f2, limit) = parts::field(t("Events per room (newest first)"), "1000");
    limit.set_input_purpose(gtk::InputPurpose::Digits);
    limit.set_max_length(6);
    b.append(&f1);
    b.append(&f2);
    let body = match &i.rooms {
        Some(r) => p(
            "The content of this account's messages and other events is removed for everyone, in the {n} room it is in or banned from. The account itself stays. This can't be undone.",
            "The content of this account's messages and other events is removed for everyone, in all {n} rooms it is in or banned from. The account itself stays. This can't be undone.",
            r.len() as i64,
            &[],
        ),
        None => t("The content of this account's messages and other events is removed for everyone, in every room it is in or banned from. The account itself stays. This can't be undone.").into(),
    };
    let c2 = ctx.clone();
    let (r2, l2) = (reason.clone(), limit.clone());
    parts::typed_confirm(&ctx.win, &f("Redact everything {a0} sent?", &[("a0", &i.user.label())]), &body, &i.user.name, t("Redact"), Some(b.upcast()), Some((limit.clone(), 1..=100_000)), move || {
        let Ok(n) = l2.text().trim().parse::<i64>() else { return };
        let Some(c) = client() else { return };
        let (id, reason, c3) = (c2.id.clone(), Some(r2.text().trim().to_string()), c2.clone());
        parts::run(&c2.win, &c2.busy, None, async move { c.redact_user(&id, reason, n).await }, move |rid| redact_progress(&c3, &rid));
    });
}

/// Follows the background redaction with GET /_synapse/admin/v1/user/redact_status/<redact_id>.
fn redact_progress(ctx: &Rc<Ctx>, redact_id: &str) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let running = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let spin = adw::Spinner::builder().width_request(20).height_request(20).build();
    let state = gtk::Label::builder().label(t("Waiting to start")).xalign(0.0).wrap(true).build();
    running.append(&spin);
    running.append(&state);
    b.append(&running);
    let warn = widgets::text(t("Couldn't check the progress just now; trying again."), &["caption", "warning-text"]);
    warn.set_visible(false);
    b.append(&warn);
    let err = widgets::text("", &["error-text"]);
    err.set_visible(false);
    b.append(&err);
    let done = widgets::text("", &["caption", "dim-label"]);
    done.set_visible(false);
    b.append(&done);
    b.append(&widgets::text(&f("Redaction ID: {a0}", &[("a0", &redact_id)]), &["mono", "caption", "dim-label"]));
    let d = adw::AlertDialog::new(Some(t("Redacting…")), None);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_extra_child(Some(&b));
    d.add_response("close", t("Close (keeps running)"));
    d.set_can_close(true);
    let alive = Rc::new(Cell::new(true));
    {
        let (alive, c2) = (alive.clone(), ctx.clone());
        d.connect_response(None, move |_, _| {
            alive.set(false);
            load(&c2);
        });
    }
    d.present(Some(ctx.win.widget()));
    let id = redact_id.to_string();
    rt::spawn_local(async move {
        loop {
            if !alive.get() {
                return;
            }
            let Some(c) = client() else { return };
            let i2 = id.clone();
            match rt::run(async move { c.redact_status(&i2).await }).await {
                Ok(s) => {
                    warn.set_visible(false);
                    state.set_label(if s.status == "active" { t("Redacting messages") } else { t("Waiting to start") });
                    if let Some(e) = &s.error {
                        err.set_label(e);
                        err.set_visible(true);
                    }
                    if s.finished() {
                        running.set_visible(false);
                        d.set_heading(Some(if s.status == "complete" { t("Redaction finished") } else { t("Redaction failed") }));
                        d.set_response_label("close", t("Done"));
                        if s.status == "complete" {
                            let n = s.failed.len() as i64;
                            done.set_label(&if n == 0 {
                                t("Everything found was redacted.").to_string()
                            } else {
                                p("{n} event couldn't be redacted: {a0}", "{n} events couldn't be redacted. First error: {a0}", n, &[("a0", &s.failed.first().map(|e| e.chars().take(200).collect::<String>()).unwrap_or_default())])
                            });
                            if n > 0 {
                                done.add_css_class("warning-text");
                            }
                            done.set_visible(true);
                        }
                        return;
                    }
                }
                Err(_) => warn.set_visible(true),
            }
            glib::timeout_future_seconds(2).await;
        }
    });
}

/// Edits an account's e-mail addresses and phone numbers (ThreepidsDialog). Saving replaces the whole
/// list on the server, so the change is applied to the list as it is at that moment.
fn threepids_dialog(ctx: &Rc<Ctx>, u: &AdminUser) {
    let list: Rc<RefCell<Vec<Threepid>>> = Rc::new(RefCell::new(u.threepids.clone()));
    let before: Vec<(String, String)> = u.threepids.iter().map(|t| (t.medium.clone(), t.address.clone())).collect();
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let items = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.append(&items);
    let kinds = gtk::Box::builder().css_classes(["linked"]).homogeneous(true).build();
    let email_b = gtk::ToggleButton::with_label(t("E-mail"));
    let phone_b = gtk::ToggleButton::with_label(t("Phone"));
    phone_b.set_group(Some(&email_b));
    email_b.set_active(true);
    kinds.append(&email_b);
    kinds.append(&phone_b);
    // Large text: the two under each other, and "Remove" under its address, or the sheet is wider than the phone.
    let large = gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() as f64 / 98304.0 > 1.35);
    if large {
        kinds.set_orientation(gtk::Orientation::Vertical);
    }
    b.append(&kinds);
    let (fbox, entry) = parts::field(t("E-mail address"), "");
    entry.set_input_purpose(gtk::InputPurpose::Email);
    b.append(&fbox);
    let add = gtk::Button::builder().label(t("Add to the list")).css_classes(["flat"]).halign(gtk::Align::Start).build();
    b.append(&add);
    let changes = widgets::text("", &["caption"]);
    b.append(&changes);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(420).child(&b).build();
    let d = parts::form_dialog(&ctx.win, t("E-mail and phone"), Some(&f("E-mail addresses and phone numbers of {a0}. They're used to reset the password and to find the account. Saving replaces the list on the server with what you see here.", &[("a0", &u.name)])), &sc, t("Save"), false);

    let refresh: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let r: Rc<dyn Fn()> = {
        let (list, items, changes, d, before, refresh, entry, add, phone_b) = (list.clone(), items.clone(), changes.clone(), d.clone(), before.clone(), refresh.clone(), entry.clone(), add.clone(), phone_b.clone());
        Rc::new(move || {
            while let Some(c) = items.first_child() {
                items.remove(&c);
                crate::ui::release::removed(&c);
            }
            if list.borrow().is_empty() {
                items.append(&widgets::text(t("None"), &["dim-label"]));
            }
            for (i, tp) in list.borrow().iter().enumerate() {
                let row = gtk::Box::new(if large { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, if large { 0 } else { 8 });
                let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
                col.set_hexpand(true);
                col.append(&gtk::Label::builder().label(&tp.address).attributes(&parts::no_hyphens()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["mono"]).build());
                col.append(&gtk::Label::builder().label(match tp.medium.as_str() { "email" => t("E-mail"), "msisdn" => t("Phone"), m => m }).xalign(0.0).css_classes(["caption", "dim-label"]).build());
                row.append(&col);
                let rm = gtk::Button::builder().label(t("Remove")).css_classes(["flat", "error-text"]).valign(gtk::Align::Center).halign(if large { gtk::Align::Start } else { gtk::Align::Fill }).build();
                let (list, refresh) = (list.clone(), refresh.clone());
                rm.connect_clicked(move |_| {
                    list.borrow_mut().remove(i);
                    if let Some(r) = refresh.borrow().clone() {
                        r();
                    }
                });
                row.append(&rm);
                items.append(&row);
            }
            let after: Vec<(String, String)> = list.borrow().iter().map(|t| (t.medium.clone(), t.address.clone())).collect();
            let removed = before.iter().filter(|x| !after.contains(x)).count();
            let added = after.iter().filter(|x| !before.contains(x)).count();
            changes.set_label(&f("Saving adds {a0} and removes {a1}", &[("a0", &added), ("a1", &removed)]));
            changes.set_visible(added > 0 || removed > 0);
            if removed > 0 { changes.add_css_class("warning-text") } else { changes.remove_css_class("warning-text") }
            d.set_response_enabled("ok", added > 0 || removed > 0);
            let phone = phone_b.is_active();
            let parsed = if phone { threepid::phone(&entry.text()) } else { threepid::email(&entry.text()) };
            let medium = if phone { "msisdn" } else { "email" };
            let dup = parsed.as_ref().is_some_and(|p| list.borrow().iter().any(|t| t.medium == medium && &t.address == p));
            add.set_sensitive(parsed.is_some() && !dup);
        })
    };
    refresh.replace(Some(r.clone()));
    r();
    {
        let r = r.clone();
        entry.connect_changed(move |_| r());
    }
    {
        let (r, entry, fbox) = (r.clone(), entry.clone(), fbox.clone());
        phone_b.connect_toggled(move |b| {
            entry.set_text("");
            entry.set_input_purpose(if b.is_active() { gtk::InputPurpose::Phone } else { gtk::InputPurpose::Email });
            if let Some(l) = fbox.first_child().and_downcast::<gtk::Label>() {
                l.set_label(if b.is_active() { t("Phone number with country code") } else { t("E-mail address") });
            }
            r();
        });
    }
    {
        let (r, entry, list, phone_b) = (r.clone(), entry.clone(), list.clone(), phone_b.clone());
        add.connect_clicked(move |_| {
            let phone = phone_b.is_active();
            let parsed = if phone { threepid::phone(&entry.text()) } else { threepid::email(&entry.text()) };
            if let Some(a) = parsed {
                list.borrow_mut().push(Threepid { medium: if phone { "msisdn".into() } else { "email".into() }, address: a });
            }
            entry.set_text("");
            r();
        });
    }
    let c2 = ctx.clone();
    d.connect_response(Some("ok"), move |_, _| {
        let Some(c) = client() else { return };
        let wanted: Vec<Threepid> = list.borrow().clone();
        let before = before.clone();
        let id = c2.id.clone();
        change(&c2, t("Saved"), async move {
            // The API replaces the whole list, so the change is applied to what the server has now.
            let key = |t: &Threepid| (t.medium.clone(), t.address.clone());
            let want: Vec<(String, String)> = wanted.iter().map(key).collect();
            let removed: Vec<(String, String)> = before.iter().filter(|x| !want.contains(x)).cloned().collect();
            let added: Vec<Threepid> = wanted.iter().filter(|t| !before.contains(&key(t))).cloned().collect();
            let current = c.threepids_to_change(&id).await?;
            let mut next: Vec<Threepid> = current.iter().filter(|t| !removed.contains(&key(t))).cloned().collect();
            for a in added {
                if !current.iter().any(|t| key(t) == key(&a)) {
                    next.push(a);
                }
            }
            c.set_threepids(&id, &next).await
        });
    });
    d.present(Some(ctx.win.widget()));
    entry.grab_focus();
}
