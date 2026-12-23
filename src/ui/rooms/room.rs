// SPDX-License-Identifier: GPL-3.0-only
//! One room (RoomScreen.kt): its settings, state and members, the message browser, and the admin
//! actions: make me room admin, remove a local member, block, quarantine all media, purge old
//! history and delete, with live progress from the server.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::admin::AdminRoom;
use crate::api::{ApiError, J};
use crate::data::session;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::parts::{self, Busy};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

struct Info {
    room: AdminRoom,
    members: Option<Vec<String>>,
    state_types: Option<BTreeMap<String, usize>>,
    block: Option<(bool, Option<String>)>,
    /// Loose ends of the room's history (forward extremities); None when the server didn't say.
    loose_ends: Option<i64>,
}

struct Ctx {
    win: Window,
    id: String,
    holder: gtk::Box,
    busy: Busy,
    page: adw::NavigationPage,
    loaded: Cell<bool>,
    /// A dialog to open once loaded (testing hooks: "purge", "delete").
    then: std::cell::RefCell<Option<String>>,
}

pub fn open(win: &Window, room_id: &str) {
    open_with(win, room_id, None);
}

/// Opens the room and then one of its dialogs (for checking screens on a device).
pub fn open_with(win: &Window, room_id: &str, then: Option<&str>) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (page, _) = widgets::page(t("Room"), &widgets::scroll(&holder));
    let ctx = Rc::new(Ctx { win: win.clone(), id: room_id.to_string(), holder, busy: Busy::default(), page: page.clone(), loaded: Cell::new(false), then: std::cell::RefCell::new(then.map(str::to_string)) });
    win.push(&page);
    load(&ctx);
}

fn load(ctx: &Rc<Ctx>) {
    if !ctx.loaded.get() {
        while let Some(c) = ctx.holder.first_child() {
            ctx.holder.remove(&c);
            crate::ui::release::removed(&c);
        }
        ctx.holder.append(&widgets::loading());
    }
    let Some(c) = session::client() else { return };
    let (id, ctx) = (ctx.id.clone(), ctx.clone());
    rt::spawn_local(async move {
        let r = rt::run(async move {
            let (room, members, state, block, loose) = tokio::join!(c.room(&id), c.room_members(&id), c.room_state(&id), c.block_status(&id), c.forward_extremities(&id));
            let state_types = state.ok().map(|events| {
                let mut m = BTreeMap::new();
                for e in &events {
                    if let Some(ty) = e.s("type") {
                        *m.entry(ty).or_insert(0usize) += 1;
                    }
                }
                m
            });
            Ok::<_, ApiError>(Info { room: room?, members: members.ok(), state_types, block: block.ok(), loose_ends: loose.ok() })
        })
        .await;
        while let Some(c) = ctx.holder.first_child() {
            ctx.holder.remove(&c);
            crate::ui::release::removed(&c);
        }
        match r {
            Ok(i) => {
                ctx.loaded.set(true);
                ctx.page.set_title(&i.room.label());
                let i = Rc::new(i);
                ctx.holder.append(&content(&ctx, &i));
                match ctx.then.take().as_deref() {
                    Some("purge") => purge_dialog(&ctx, &i.room),
                    Some("delete") => delete_dialog(&ctx, &i.room, &session::active().map(|s| s.user_id).unwrap_or_default()),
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

fn change<T: Send + 'static>(ctx: &Rc<Ctx>, success: &str, fut: impl std::future::Future<Output = Result<T, ApiError>> + Send + 'static) {
    let c2 = ctx.clone();
    parts::run(&ctx.win, &ctx.busy, Some(success.to_string()), fut, move |_| {
        crate::ui::rooms::mark_dirty();
        load(&c2);
    });
}

fn content(ctx: &Rc<Ctx>, i: &Rc<Info>) -> gtk::Box {
    let body = widgets::column();
    let r = &i.room;
    let server = session::active();
    let read_only = server.as_ref().is_none_or(|s| s.read_only);
    let me = server.as_ref().map(|s| s.user_id.clone()).unwrap_or_default();
    let is_local = |m: &str| server.as_ref().is_some_and(|s| s.is_local(m));

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.set_margin_start(18);
    head.set_margin_end(18);
    head.set_margin_top(8);
    head.set_margin_bottom(8);
    head.append(&parts::avatar(r.avatar.as_deref(), &r.label(), 64));
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_valign(gtk::Align::Center);
    col.append(&gtk::Label::builder().label(r.label()).xalign(0.0).wrap(true).css_classes(["title-2"]).build());
    col.append(&gtk::Label::builder().label(&r.room_id).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["mono", "dim-label"]).build());
    if let Some(tp) = &r.topic {
        col.append(&gtk::Label::builder().label(tp).xalign(0.0).wrap(true).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build());
    }
    head.append(&col);
    body.append(&head);
    if let Some((true, by)) = &i.block {
        let l = widgets::text(&f("Blocked by {a0}: nobody can join it.", &[("a0", &by.clone().unwrap_or_else(|| "—".into()))]), &["error-text"]);
        l.set_margin_start(20);
        l.set_margin_end(20);
        body.append(&l);
    }

    let g = Group::new(Some(t("Room")));
    g.add(&widgets::row(t("Members"), Some(&format!("{} · {}", f("{a0} local of {a1} members", &[("a0", &r.joined_local_members), ("a1", &r.joined_members)]), f("{a0} local devices", &[("a0", &r.joined_local_devices)]))), Some("system-users-symbolic")));
    if let Some(a) = &r.canonical_alias {
        g.add(&widgets::row(t("Address"), Some(a), None));
    }
    if let Some(c) = &r.creator {
        if is_local(c) {
            let (w, c2) = (ctx.win.clone(), c.clone());
            g.add(&widgets::nav_row(t("Created by"), Some(c), None, move || crate::ui::users::user::open(&w, &c2)));
        } else {
            g.add(&widgets::row(t("Created by"), Some(c), None));
        }
    }
    let mut access = vec![(if r.public { t("Listed in the room directory") } else { t("Not in the room directory") }).to_string()];
    if let Some(j) = &r.join_rules {
        access.push(f("Join rule: {a0}", &[("a0", j)]));
    }
    access.push((if r.federatable { t("Open to other servers") } else { t("Only for people on this server") }).into());
    if let Some(ga) = &r.guest_access {
        access.push(f("Guest access: {a0}", &[("a0", ga)]));
    }
    let ar = widgets::row(t("Access"), Some(&access.join("\n")), Some("web-browser-symbolic"));
    ar.set_subtitle_lines(6);
    g.add(&ar);
    let mut details = vec![];
    if let Some(v) = &r.version {
        details.push(f("Room version {a0}", &[("a0", v)]));
    }
    details.push((if r.encryption.is_some() { t("End-to-end encrypted") } else { t("Not encrypted") }).into());
    if let Some(h) = &r.history_visibility {
        details.push(f("History visible to: {a0}", &[("a0", h)]));
    }
    details.push(f("{a0} state events", &[("a0", &r.state_events)]));
    if r.is_space() {
        details.push(t("This is a space").into());
    }
    if r.tombstoned {
        details.push(f("Replaced by {a0}", &[("a0", &r.replacement_room.clone().unwrap_or_else(|| "—".into()))]));
    }
    let dr = widgets::row(t("Details"), Some(&details.join("\n")), Some("dialog-information-symbolic"));
    dr.set_subtitle_lines(8);
    g.add(&dr);
    let (w, id) = (ctx.win.clone(), ctx.id.clone());
    g.add(&widgets::nav_row(t("Messages"), Some(t("Browse what was sent in this room, newest first")), Some("chat-message-new-symbolic"), move || crate::ui::rooms::messages::open(&w, &id)));
    if let Some(types) = i.state_types.as_ref().filter(|m| !m.is_empty()) {
        let mut v: Vec<(&String, &usize)> = types.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        let text = v.iter().take(8).map(|(k, n)| format!("{k}: {n}")).collect::<Vec<_>>().join("\n");
        let sr = widgets::row(t("State events by type"), Some(&text), None);
        sr.set_subtitle_lines(8);
        sr.add_css_class("mono-subtitle");
        g.add(&sr);
    }
    body.append(&g.root);

    let members = i.members.clone();
    let local: Vec<String> = members.clone().unwrap_or_default().into_iter().filter(|m| is_local(m)).collect();
    let g = Group::new(Some(&f("Members ({a0})", &[("a0", &members.as_ref().map(|m| m.len()).unwrap_or(0))]))).with_footer(t("People on your server come first; tap one to manage the account."));
    match &members {
        None => g.add(&widgets::row(t("Couldn't load"), None, None)),
        Some(all) => {
            // Local members first: they can be opened and managed.
            let ordered: Vec<String> = local.iter().cloned().chain(all.iter().filter(|m| !local.contains(m)).cloned()).collect();
            for m in ordered.iter().take(100) {
                if local.contains(m) {
                    let (w, m2) = (ctx.win.clone(), m.clone());
                    let row = widgets::nav_row(m, None, Some("avatar-default-symbolic"), move || crate::ui::users::user::open(&w, &m2));
                    parts::tint(&row, "ok");
                    g.add(&row);
                } else {
                    g.add(&widgets::row(m, None, Some("avatar-default-symbolic")));
                }
            }
            if all.len() > 100 {
                g.add(&widgets::row(&f("and {a0} more", &[("a0", &(all.len() - 100))]), None, None));
            }
        }
    }
    body.append(&g.root);

    if !read_only {
        let g = Group::new(Some(t("Moderation")));
        {
            let (c2, me) = (ctx.clone(), me.clone());
            g.add(&widgets::button_row(t("Make me room admin"), Some(t("Gives your admin account the highest power level in this room")), Some("security-high-symbolic"), move || {
                let (c3, me2) = (c2.clone(), me.clone());
                widgets::confirm(&c2.win, t("Make me room admin"), Some(&f("Synapse joins {a0} to this room (or invites it, if needed) with the highest power level, using a local member who already has it. Other members see this in the room.", &[("a0", &me)])), t("Make me admin"), false, move || {
                    let Some(c) = session::client() else { return };
                    let (id, me3) = (c3.id.clone(), me2.clone());
                    change(&c3, t("You're room admin now"), async move { c.make_room_admin(&id, &me3).await });
                });
            }));
        }
        if !local.is_empty() {
            let (c2, local2) = (ctx.clone(), local.clone());
            g.add(&widgets::button_row(t("Remove someone from the room"), Some(t("Kicks a local member, as your admin account")), Some("list-remove-symbolic"), move || {
                let c3 = c2.clone();
                widgets::choose(&c2.win, t("Remove someone from the room"), None, local2.iter().map(|m| (m.clone(), m.clone())).collect(), None, move |m| kick_dialog(&c3, &m));
            }));
        }
        g.add(&block_switch(ctx, i.block.as_ref().is_some_and(|b| b.0)));
        {
            let c2 = ctx.clone();
            g.add(&widgets::button_row(t("Quarantine all media"), Some(t("Every file shared in this room stops being served")), Some("action-unavailable-symbolic"), move || {
                let c3 = c2.clone();
                widgets::confirm(&c2.win, t("Quarantine all media in this room?"), Some(t("All local and remote media in this room stops being served to anyone. Protected media is skipped. The files stay on disk.")), t("Quarantine"), true, move || {
                    let Some(c) = session::client() else { return };
                    let (id, w) = (c3.id.clone(), c3.win.clone());
                    parts::run(&c3.win, &c3.busy, None, async move { c.quarantine_room_media(&id).await }, move |n| w.toast(&f("{a0} files quarantined", &[("a0", &n)])));
                });
            }));
        }
        // More than one loose end is normal for a moment; many make the room slow for everyone.
        if let Some(n) = i.loose_ends.filter(|n| *n > 1) {
            let c2 = ctx.clone();
            g.add(&widgets::button_row(t("Clear loose ends"), Some(&f("{a0} loose ends in this room's history; many of them make a room slow", &[("a0", &n)])), Some("edit-clear-all-symbolic"), move || {
                let c3 = c2.clone();
                widgets::confirm(&c2.win, t("Clear loose ends?"), Some(t("Synapse removes the room's extra forward extremities and keeps the newest one. Do this only for a room that has become slow; the room may miss a few messages from other servers until they are fetched again.")), t("Clear"), true, move || {
                    let Some(c) = session::client() else { return };
                    let (id, w, c4) = (c3.id.clone(), c3.win.clone(), c3.clone());
                    parts::run(&c3.win, &c3.busy, None, async move { c.delete_forward_extremities(&id).await }, move |n| {
                        w.toast(&f("{a0} loose ends cleared", &[("a0", &n)]));
                        c4.loaded.set(false);
                        load(&c4);
                    });
                });
            }));
        }
        {
            let (c2, i2) = (ctx.clone(), i.clone());
            let row = widgets::button_row(t("Purge old history"), Some(t("Deletes old messages from the server's database to free space")), Some("user-trash-symbolic"), move || purge_dialog(&c2, &i2.room));
            parts::danger(&row);
            g.add(&row);
        }
        body.append(&g.root);
        let g = Group::new(None).with_footer(t("Deleting a room can't be undone. It runs in the background on the server; SynapseCtrl shows its progress."));
        let (c2, i2) = (ctx.clone(), i.clone());
        let row = widgets::button_row(t("Delete room"), Some(t("Remove everyone from your server and delete it")), Some("edit-delete-symbolic"), move || delete_dialog(&c2, &i2.room, &me));
        parts::danger(&row);
        g.add(&row);
        body.append(&g.root);
    }
    body
}

fn block_switch(ctx: &Rc<Ctx>, blocked: bool) -> adw::SwitchRow {
    let guard = Rc::new(Cell::new(false));
    let row = widgets::switch_row(t("Block room"), Some(t("Nobody on your server can join it")), Some("action-unavailable-symbolic"), blocked, |_| {});
    let c2 = ctx.clone();
    row.connect_active_notify(move |r| {
        if guard.get() {
            return;
        }
        let on = r.is_active();
        guard.set(true);
        r.set_active(!on);
        guard.set(false);
        let c3 = c2.clone();
        let (title, body, label) = if on { (t("Block this room?"), t("Nobody on your server can join it from now on. People already in it stay, and nothing is deleted."), t("Block")) } else { (t("Unblock this room?"), t("People on your server can join it again."), t("Unblock")) };
        widgets::confirm(&c2.win, title, Some(body), label, on, move || {
            let Some(c) = session::client() else { return };
            let id = c3.id.clone();
            change(&c3, t("Saved"), async move { c.set_blocked(&id, on).await });
        });
    });
    row
}

fn kick_dialog(ctx: &Rc<Ctx>, user_id: &str) {
    let (b, reason) = parts::field(t("Reason (optional)"), "");
    let d = parts::form_dialog(&ctx.win, &f("Remove {a0}?", &[("a0", &user_id)]), Some(t("The admin API can't remove people from rooms, so this is a normal kick by your admin account. It only works if your account is in the room with enough power: use Make me room admin first. They can join again unless the room is invite-only.")), &b, t("Remove"), true);
    let (c2, u) = (ctx.clone(), user_id.to_string());
    d.connect_response(Some("ok"), move |_, _| {
        let Some(c) = session::client() else { return };
        let (id, u2, r) = (c2.id.clone(), u.clone(), reason.text().trim().to_string());
        change(&c2, t("Removed from the room"), async move { c.kick(&id, &u2, Some(r)).await });
    });
    d.present(Some(ctx.win.widget()));
}

fn purge_dialog(ctx: &Rc<Ctx>, room: &AdminRoom) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let (fd, days) = parts::field(t("Older than (days)"), "90");
    days.set_input_purpose(gtk::InputPurpose::Digits);
    days.set_max_length(5);
    b.append(&fd);
    let (cb, local) = parts::check(t("Also messages from this server's users"), Some(t("Off: only messages that came from other servers are deleted (those servers still have them). On: your own users' messages go too, and this server may hold the only copy.")), false);
    b.append(&cb);
    let c2 = ctx.clone();
    parts::typed_confirm(&ctx.win, &f("Purge old history of {a0}?", &[("a0", &room.label())]), t("Messages older than the number of days below are deleted from this server's database. Members can't scroll back to them any more. Room settings, memberships and the newest message always stay."), &room.room_id, t("Purge"), Some(b.upcast()), move || {
        let Some(n) = days.text().trim().parse::<i64>().ok().filter(|n| (1..=36_500).contains(n)) else {
            c2.win.toast(t("Older than (days)"));
            return;
        };
        let Some(c) = session::client() else { return };
        let (id, del_local, c3) = (c2.id.clone(), local.is_active(), c2.clone());
        let before = crate::fmt::now_ms() - n * 86_400_000;
        parts::run(&c2.win, &c2.busy, None, async move { c.purge_history(&id, before, del_local).await }, move |pid| {
            // Without an id there is no status to follow: say it started instead of opening the dialog.
            if pid.trim().is_empty() {
                c3.win.toast(t("Purge started. Synapse gave no ID, so its progress can't be followed here."));
            } else {
                job_progress(&c3, Job::Purge(pid));
            }
        });
    });
}

fn delete_dialog(ctx: &Rc<Ctx>, room: &AdminRoom, me: &str) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let (b1, block) = parts::check(t("Block it"), Some(t("Nobody on your server can join it again")), true);
    let (b2, purge) = parts::check(t("Purge"), Some(t("Remove every trace of it from the database")), true);
    let (b3, mv) = parts::check(t("Move members to a new room"), Some(&f("A new room made by {a0}, with a message saying what happened", &[("a0", &me)])), false);
    b.append(&b1);
    b.append(&b2);
    b.append(&b3);
    let (fname, name) = parts::field(t("Name of the new room"), "");
    let (fmsg, msg) = parts::field(t("Message in the new room"), "");
    fname.set_visible(false);
    fmsg.set_visible(false);
    b.append(&fname);
    b.append(&fmsg);
    {
        let (fname, fmsg) = (fname.clone(), fmsg.clone());
        mv.connect_toggled(move |c| {
            fname.set_visible(c.is_active());
            fmsg.set_visible(c.is_active());
        });
    }
    let (c2, me2) = (ctx.clone(), me.to_string());
    parts::typed_confirm(&ctx.win, &f("Delete {a0}?", &[("a0", &room.label())]), &f("The {a0} members from your server are removed from the room, and its history is deleted from your server. People on other servers keep their copy.", &[("a0", &room.joined_local_members)]), &room.room_id, t("Delete room"), Some(b.upcast()), move || {
        let Some(c) = session::client() else { return };
        let (id, bl, pu, c3) = (c2.id.clone(), block.is_active(), purge.is_active(), c2.clone());
        let mover = mv.is_active().then(|| me2.clone());
        let (n, m) = (Some(name.text().trim().to_string()), Some(msg.text().trim().to_string()));
        parts::run(&c2.win, &c2.busy, None, async move { c.delete_room(&id, bl, pu, mover, n, m).await }, move |did| {
            crate::ui::rooms::mark_dirty();
            if did.trim().is_empty() {
                c3.win.toast(t("Room deletion started. Synapse gave no ID, so its progress can't be followed here."));
            } else {
                job_progress(&c3, Job::Delete(did));
            }
        });
    });
}

enum Job {
    Purge(String),
    Delete(String),
}

/// What decides when following a background job stops (StatusPoll.kt): Synapse keeps these statuses
/// only in memory for a while and loses them on restart, so "not found" or five failed checks in a
/// row end the polling.
const MAX_FAILURES: u32 = 5;

/// Follows a purge or a room deletion every 2 seconds, only while SynapseCtrl is on screen.
fn job_progress(ctx: &Rc<Ctx>, job: Job) {
    let is_delete = matches!(job, Job::Delete(_));
    let id = match &job {
        Job::Purge(i) | Job::Delete(i) => i.clone(),
    };
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let running = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    running.append(&adw::Spinner::builder().width_request(20).height_request(20).build());
    let state = gtk::Label::builder().label(if is_delete { t("Waiting to start") } else { t("Deleting old messages") }).xalign(0.0).wrap(true).build();
    running.append(&state);
    b.append(&running);
    let warn = widgets::text(t("Couldn't check the progress just now; trying again."), &["caption", "warning-text"]);
    warn.set_visible(false);
    b.append(&warn);
    let gone = widgets::text(if is_delete { t("Synapse no longer has the progress of this deletion. It keeps it only for a while after the deletion ends and forgets it when it restarts, or it couldn't be checked several times in a row. Check the room list to see whether the room is gone.") } else { t("Synapse no longer has the progress of this purge. It keeps it only for a while after the purge ends and forgets it when it restarts, or it couldn't be checked several times in a row. Look at the room's messages to see whether the old ones are gone.") }, &["warning-text"]);
    gone.set_visible(false);
    b.append(&gone);
    let err = widgets::text("", &["error-text"]);
    err.set_visible(false);
    b.append(&err);
    let extra = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&extra);
    b.append(&widgets::text(&if is_delete { f("Deletion {a0}", &[("a0", &id)]) } else { f("Purge ID: {a0}", &[("a0", &id)]) }, &["mono", "caption", "dim-label"]));
    let d = adw::AlertDialog::new(Some(if is_delete { t("Deleting the room…") } else { t("Purging…") }), None);
    d.set_extra_child(Some(&b));
    d.add_response("close", t("Close (keeps running)"));
    let alive = Rc::new(Cell::new(true));
    {
        let (alive, c2) = (alive.clone(), ctx.clone());
        d.connect_response(None, move |_, _| {
            alive.set(false);
            if is_delete {
                c2.win.pop();
            } else {
                load(&c2);
            }
        });
    }
    d.present(Some(ctx.win.widget()));
    let win = ctx.win.clone();
    rt::spawn_local(async move {
        let mut failures = 0;
        loop {
            if !alive.get() {
                return;
            }
            // Only while SynapseCtrl is on screen: nothing is asked in the background.
            if !win.widget().is_active() {
                glib::timeout_future(std::time::Duration::from_millis(700)).await;
                continue;
            }
            let Some(c) = session::client() else { return };
            let i2 = id.clone();
            let r = rt::run(async move {
                if is_delete {
                    c.delete_status(&i2).await.map(Ok)
                } else {
                    c.purge_status(&i2).await.map(Err)
                }
            })
            .await;
            let finish = |title: &str| {
                running.set_visible(false);
                d.set_heading(Some(title));
                d.set_response_label("close", t("Done"));
            };
            match r {
                Ok(status) => {
                    failures = 0;
                    warn.set_visible(false);
                    let (st, error) = match &status {
                        Ok(ds) => (ds.status.clone(), ds.error.clone()),
                        Err((s, e)) => (s.clone(), e.clone()),
                    };
                    if let Some(e) = error {
                        err.set_label(&e);
                        err.set_visible(true);
                    }
                    if let Ok(ds) = &status {
                        state.set_label(if ds.status == "active" { t("Removing members and purging history") } else { t("Waiting to start") });
                        while let Some(ch) = extra.first_child() {
                            extra.remove(&ch);
                            crate::ui::release::removed(&ch);
                        }
                        if !ds.kicked.is_empty() {
                            extra.append(&widgets::text(&f("{a0} members removed", &[("a0", &ds.kicked.len())]), &["caption"]));
                        }
                        if !ds.failed_to_kick.is_empty() {
                            extra.append(&widgets::text(&f("Couldn't remove: {a0}", &[("a0", &ds.failed_to_kick.join(", "))]), &["caption", "warning-text"]));
                        }
                        if !ds.local_aliases.is_empty() {
                            extra.append(&widgets::text(&f("Addresses moved: {a0}", &[("a0", &ds.local_aliases.join(", "))]), &["caption"]));
                        }
                        if let Some(n) = &ds.new_room_id {
                            extra.append(&widgets::text(&f("New room: {a0}", &[("a0", n)]), &["caption"]));
                        }
                    }
                    if st == "complete" || st == "failed" {
                        let ok = st == "complete";
                        finish(match (is_delete, ok) {
                            (true, true) => t("Room deleted"),
                            (true, false) => t("Deleting the room failed"),
                            (false, true) => t("Purge finished"),
                            (false, false) => t("Purge failed"),
                        });
                        if !is_delete && ok {
                            extra.append(&widgets::text(t("The space is free for Synapse to reuse. Giving it back to the disk needs a VACUUM FULL on the database."), &["caption", "dim-label"]));
                        }
                        return;
                    }
                }
                Err(e) => {
                    failures += 1;
                    if matches!(e, ApiError::NotFound(_)) || failures >= MAX_FAILURES {
                        warn.set_visible(false);
                        gone.set_visible(true);
                        finish(if is_delete { t("Deletion status unavailable") } else { t("Purge status unavailable") });
                        return;
                    }
                    warn.set_visible(true);
                }
            }
            glib::timeout_future_seconds(2).await;
        }
    });
}
