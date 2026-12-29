// SPDX-License-Identifier: GPL-3.0-only
//! The events of a room, newest first, straight from the server's database (RoomMessagesScreen.kt,
//! GET /_synapse/admin/v1/rooms/<room_id>/messages). Encrypted rooms only show that a message was
//! sent, by whom and when: the server can't read them either. Tap an event for all of it. Reads only.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use serde_json::Value;

use crate::api::J;
use crate::data::session;
use crate::fmt;
use crate::i18n::t;
use crate::ui::parts::{self, Paged};
use crate::ui::widgets;
use crate::ui::window::Window;

fn event_row(win: &Window, e: &Value) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.append(&gtk::Label::builder().label(e.s("sender").unwrap_or_default()).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["sender"]).build());
    if let Some(ts) = e.i("origin_server_ts").filter(|t| *t > 0) {
        top.append(&gtk::Label::builder().label(fmt::date_time(ts)).css_classes(["caption", "dim-label"]).build());
    }
    b.append(&top);
    let ty = e.s("type").unwrap_or_default();
    let content = e.o("content");
    let redacted = e.o("unsigned").get("redacted_because").is_some();
    let body = content.s("body");
    let l = if redacted {
        gtk::Label::builder().label(t("Redacted")).css_classes(["dim-label"]).build()
    } else if ty == "m.room.encrypted" {
        gtk::Label::builder().label(t("Encrypted message")).css_classes(["dim-label"]).build()
    } else if let (true, Some(b)) = (ty == "m.room.message", body) {
        gtk::Label::builder().label(b).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(8).ellipsize(gtk::pango::EllipsizeMode::End).build()
    } else {
        let mut s = if ty.is_empty() { t("Event").to_string() } else { ty.clone() };
        if let Some(k) = e.s("state_key").filter(|k| !k.trim().is_empty()) {
            s = format!("{s} · {k}");
        }
        gtk::Label::builder().label(s).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption", "dim-label"]).build()
    };
    l.set_xalign(0.0);
    b.append(&l);
    let (w, ev) = (win.clone(), e.clone());
    parts::list_row(&b, Some(Rc::new(move || show_event(&w, &ev))))
}

fn show_event(win: &Window, e: &Value) {
    let text = parts::pretty(e);
    let ty = e.s("type").unwrap_or_else(|| t("Event").into());
    let l = gtk::Label::builder().label(&text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["json"]).build();
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(460).child(&l).build();
    // A click in the text doesn't jump to its beginning.
    crate::ui::stays::stays(&sc);
    let d = adw::AlertDialog::new(Some(&ty), None);
    d.set_extra_child(Some(&sc));
    d.add_responses(&[("copy", t("Copy")), ("done", t("Done"))]);
    d.set_default_response(Some("done"));
    d.set_close_response("done");
    let w = win.clone();
    d.connect_response(Some("copy"), move |_, _| widgets::copy(&w, &text));
    d.present(Some(win.widget()));
}

pub fn open(win: &Window, room_id: &str) {
    let id = room_id.to_string();
    let seen: Rc<RefCell<HashSet<String>>> = Rc::new(RefCell::new(HashSet::new()));
    let w = win.clone();
    let list = {
        let seen = seen.clone();
        Paged::new(
            move |from: Option<String>| {
                let (c, id) = (session::client(), id.clone());
                if from.is_none() {
                    seen.borrow_mut().clear();
                }
                Box::pin(async move {
                    let c = c.ok_or(crate::api::ApiError::Locked)?;
                    let (chunk, end) = c.room_messages(&id, from.clone(), 30).await?;
                    // No "end", or the same token again: nothing older.
                    let next = end.filter(|e| !e.trim().is_empty() && Some(e) != from.as_ref());
                    Ok((chunk, next, 0))
                })
            },
            move |e: &Value| event_row(&w, e),
            |_| t("Straight from the server's database, newest first. Tap an event for all of it. In encrypted rooms the server only knows who sent something and when.").to_string(),
            || widgets::empty("chat-message-new-symbolic", t("No events"), Some(t("The server has no events for this room."))).upcast(),
        )
    };
    {
        let seen = seen.clone();
        list.set_filter(Some(Box::new(move |e: &Value| {
            let id = e.s("event_id").unwrap_or_default();
            !id.is_empty() && seen.borrow_mut().insert(id)
        })));
    }
    list.set_more_label(t("Load older"));
    let col = widgets::column();
    col.append(&list.root);
    let sc = widgets::scroll(&col);
    list.reload();
    // (This also keeps the list's code while the page is there: its button only knows it weakly.)
    crate::ui::pull::on_pull(&sc, move || list.reload());
    let (page, _) = widgets::page(t("Messages"), &sc);
    win.push(&page);
}
