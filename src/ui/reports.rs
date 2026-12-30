// SPDX-License-Identifier: GPL-3.0-only
//! Reports (ReportsScreen.kt, ReportScreen.kt): event reports with the reported message, reporter,
//! sender and room; user reports; and federation: every server yours talks to, failing ones first,
//! with "reset connection" for a server that's back.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::admin::{Destination, EventReport, UserReport};
use crate::api::{ApiError, J};
use crate::data::session;
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::parts::{self, Busy, Paged};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Events,
    Users,
    Federation,
}

thread_local! {
    static DIRTY: Cell<bool> = const { Cell::new(false) };
}

fn report_row(win: &Window, r: &EventReport) -> gtk::ListBoxRow {
    let mut lines = vec![f("Against {a0}", &[("a0", &r.sender)]), f("In {a0}", &[("a0", &r.room_label())]), f("Reported by {a0}, {a1}", &[("a0", &r.user_id), ("a1", &fmt::relative(r.received_ts))])];
    if let Some(s) = r.score {
        lines.push(f("Score {a0}", &[("a0", &s)]));
    }
    let row = widgets::nav_row(r.reason.as_deref().unwrap_or(t("No reason given")), Some(&lines.join("\n")), Some("mail-mark-important-symbolic"), || {});
    row.set_subtitle_lines(6);
    parts::tint(&row, "warn");
    let (w, id) = (win.clone(), r.id);
    row.connect_activated(move |_| open_report(&w, id));
    row.add_css_class("list-row");
    row.upcast()
}

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
    head.append(&parts::tab_title(t("Reports"), &[]));
    let stack = gtk::Stack::builder().vexpand(true).build();
    // Event reports, page by page.
    let events = {
        let w = win.clone();
        Paged::new(
            |from| {
                let c = session::client();
                Box::pin(async move { c.ok_or(ApiError::Locked)?.event_reports(from, 50).await })
            },
            move |r: &EventReport| report_row(&w, r),
            |n| f("{a0} reports, newest first", &[("a0", &n)]),
            || widgets::empty("mail-mark-important-symbolic", t("No event reports"), Some(t("When someone on your server reports a message, it shows up here."))).upcast(),
        )
    };
    let ev_col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    ev_col.append(&parts::connection_banner(win));
    ev_col.append(&events.root);
    ev_col.append(&parts::end_spacer());
    let ev_sc = widgets::scroll(&ev_col);
    {
        let e = events.clone();
        crate::ui::pull::on_pull(&ev_sc, move || e.reload());
    }
    stack.add_named(&ev_sc, Some("events"));
    let users_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add_named(&users_holder, Some("users"));
    let fed_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add_named(&fed_holder, Some("federation"));
    let view = Rc::new(Cell::new(View::Events));
    let show = {
        let (stack, users_holder, fed_holder, win, events) = (stack.clone(), users_holder.clone(), fed_holder.clone(), win.clone(), events.clone());
        move |v: View| match v {
            View::Events => {
                stack.set_visible_child_name("events");
                events.reload();
            }
            View::Users => {
                while let Some(c) = users_holder.first_child() {
                    users_holder.remove(&c);
                    crate::ui::release::removed(&c);
                }
                users_holder.append(&user_reports(&win));
                stack.set_visible_child_name("users");
            }
            View::Federation => {
                while let Some(c) = fed_holder.first_child() {
                    fed_holder.remove(&c);
                    crate::ui::release::removed(&c);
                }
                fed_holder.append(&federation_list(&win, true));
                stack.set_visible_child_name("federation");
            }
        }
    };
    let show = Rc::new(show);
    {
        let (view, show) = (view.clone(), show.clone());
        head.append(&widgets::chips(vec![(View::Events, t("Event reports").to_string()), (View::Users, t("User reports").into()), (View::Federation, t("Federation").into())], Some(View::Events), move |v| {
            view.set(v);
            show(v);
        }));
    }
    outer.append(&crate::ui::fold::Fold::new(&head, &stack));
    {
        let (view, show) = (view.clone(), show.clone());
        session::watch_active(&outer, move || show(view.get()));
    }
    {
        let (view, show) = (view.clone(), show.clone());
        outer.connect_map(move |_| {
            if DIRTY.with(|d| d.replace(false)) {
                show(view.get());
            }
        });
    }
    events.reload();
    outer.upcast()
}

fn user_reports(win: &Window) -> gtk::Widget {
    let w = win.clone();
    let busy = Busy::default();
    let holder: Rc<std::cell::RefCell<Option<Rc<Loader<Vec<UserReport>>>>>> = Rc::new(std::cell::RefCell::new(None));
    let h2 = holder.clone();
    let loader = Loader::new(
        || {
            let c = session::client();
            async move { Ok(c.ok_or(ApiError::Locked)?.user_reports(100).await?) }
        },
        move |list: Vec<UserReport>| {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
            col.append(&parts::connection_banner(&w));
            if list.is_empty() {
                col.append(&widgets::empty("system-search-symbolic", t("No user reports"), Some(t("Reports about a whole account, rather than one message, show up here."))));
            }
            let l = parts::flat_list();
            for r in &list {
                let row = widgets::button_row(&r.target_user_id, Some(&format!("{}\n{}", r.reason.as_deref().unwrap_or(t("No reason given")), f("Reported by {a0}, {a1}", &[("a0", &r.user_id), ("a1", &fmt::relative(r.received_ts))]))), Some("system-search-symbolic"), || {});
                row.set_subtitle_lines(6);
                parts::tint(&row, "warn");
                let (w2, r2, busy, h3) = (w.clone(), r.clone(), busy.clone(), h2.clone());
                row.connect_activated(move |_| user_report_sheet(&w2, &r2, &busy, &h3));
                row.add_css_class("list-row");
                l.append(&row);
            }
            col.append(&l);
            col.append(&parts::end_spacer());
            widgets::scroll(&col).upcast()
        },
    );
    holder.replace(Some(loader.clone()));
    loader.stack.clone().upcast()
}

fn user_report_sheet(win: &Window, r: &UserReport, busy: &Busy, loader: &Rc<std::cell::RefCell<Option<Rc<Loader<Vec<UserReport>>>>>>) {
    let server = session::active();
    let local = server.as_ref().is_some_and(|s| s.is_local(&r.target_user_id));
    let read_only = server.as_ref().is_none_or(|s| s.read_only);
    let mut opts: Vec<(u8, String)> = vec![];
    if local {
        opts.push((0, t("Open user").into()));
    }
    if !read_only {
        opts.push((1, t("Delete report").into()));
    }
    let body = format!("{}\n{}", r.reason.as_deref().unwrap_or(t("No reason given")), fmt::date_time(r.received_ts));
    if opts.is_empty() {
        widgets::message(win, &r.target_user_id, &body);
        return;
    }
    let (w, r2, busy, l2) = (win.clone(), r.clone(), busy.clone(), loader.clone());
    widgets::choose(win, &r.target_user_id, Some(&body), opts, None, move |v| {
        if v == 0 {
            crate::ui::users::user::open(&w, &r2.target_user_id);
            return;
        }
        let (w2, id, busy, l3) = (w.clone(), r2.id, busy.clone(), l2.clone());
        widgets::confirm(&w, t("Delete report"), Some(t("The report is removed. Nothing happens to the message or the people involved.")), t("Delete"), true, move || {
            let Some(c) = session::client() else { return };
            let l4 = l3.clone();
            parts::run(&w2, &busy, Some(t("Deleted").to_string()), async move { c.delete_user_report(id).await }, move |_| {
                let l = l4.borrow().clone();
                if let Some(l) = &l {
                    l.reload();
                }
            });
        });
    });
}

/// Federation as a list: failing servers first, then the rest alphabetically.
fn federation_list(win: &Window, in_tab: bool) -> gtk::Widget {
    let w = win.clone();
    let busy = Busy::default();
    let holder: Rc<std::cell::RefCell<Option<Rc<Loader<(Vec<Destination>, i64)>>>>> = Rc::new(std::cell::RefCell::new(None));
    let h2 = holder.clone();
    let loader = Loader::new(
        || {
            let c = session::client();
            async move {
                let (mut l, total) = c.ok_or(ApiError::Locked)?.destinations(200).await?;
                l.sort_by(|a, b| b.failing().cmp(&a.failing()).then(a.destination.cmp(&b.destination)));
                Ok((l, total))
            }
        },
        move |(list, total)| {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
            if in_tab {
                col.append(&parts::connection_banner(&w));
            }
            if list.is_empty() {
                col.append(&widgets::empty("network-workgroup-symbolic", t("No other servers yet"), Some(t("Servers your server has talked to over federation show up here."))));
            } else {
                col.append(&parts::count_line(&f("{a0} servers · {a1} failing", &[("a0", &total), ("a1", &list.iter().filter(|d| d.failing()).count())])));
                let read_only = session::read_only();
                let l = parts::flat_list();
                for d in &list {
                    let sub = if d.failing() {
                        let mut v = vec![];
                        if let Some(ft) = d.failure_ts {
                            v.push(f("Failing since {a0}", &[("a0", &fmt::date_time(ft))]));
                        }
                        v.push(f("Last tried {a0}", &[("a0", &fmt::relative(d.retry_last_ts))]));
                        if d.retry_interval > 0 {
                            v.push(f("Next try {a0}", &[("a0", &fmt::relative(d.retry_last_ts + d.retry_interval))]));
                        }
                        v.join("\n")
                    } else {
                        t("Reachable").to_string()
                    };
                    let row = if d.failing() && !read_only {
                        let (w2, dest, busy, h3) = (w.clone(), d.destination.clone(), busy.clone(), h2.clone());
                        widgets::button_row(&d.destination, Some(&sub), Some("dialog-error-symbolic"), move || {
                            let (w3, dest2, busy, h4) = (w2.clone(), dest.clone(), busy.clone(), h3.clone());
                            widgets::confirm(&w2, &f("Reset the connection to {a0}?", &[("a0", &dest)]), Some(t("Synapse forgets the failures and the waiting time, and tries this server again as soon as there's something to send. Use it after the other server is back up.")), t("Reset connection"), false, move || {
                                let Some(c) = session::client() else { return };
                                let (dest3, h5) = (dest2.clone(), h4.clone());
                                parts::run(&w3, &busy, Some(t("Connection reset").to_string()), async move { c.reset_connection(&dest3).await }, move |_| {
                                    let l = h5.borrow().clone();
                                    if let Some(l) = &l {
                                        l.reload();
                                    }
                                });
                            });
                        })
                    } else {
                        widgets::row(&d.destination, Some(&sub), Some(if d.failing() { "dialog-error-symbolic" } else { "object-select-symbolic" }))
                    };
                    row.set_subtitle_lines(4);
                    parts::tint(&row, if d.failing() { "critical" } else { "ok" });
                    row.add_css_class("list-row");
                    l.append(&row);
                }
                col.append(&l);
                let foot = widgets::text(t("Failing servers are shown first. Synapse waits longer and longer between tries; tap a failing server to reset that, so it tries again on the next message. Errors can take up to 20 minutes to show here."), &["caption", "dim-label"]);
                foot.set_margin_start(18);
                foot.set_margin_end(18);
                foot.set_margin_top(12);
                col.append(&foot);
            }
            if in_tab {
                col.append(&parts::end_spacer());
            }
            widgets::scroll(&col).upcast()
        },
    );
    holder.replace(Some(loader.clone()));
    loader.stack.clone().upcast()
}

/// Federation on its own page, from the Overview.
pub fn open_federation(win: &Window) {
    let (page, _) = widgets::page(t("Federation"), &federation_list(win, false));
    win.push(&page);
}

/// One event report: who reported what, the reported event itself, and what to do about it.
pub fn open_report(win: &Window, id: i64) {
    let busy = Busy::default();
    let w = win.clone();
    let loader = Loader::new(
        move || {
            let c = session::client();
            async move { Ok(c.ok_or(ApiError::Locked)?.event_report(id).await?) }
        },
        move |r: EventReport| report_view(&w, &busy, &r),
    );
    let (page, _) = widgets::page(&f("Report {a0}", &[("a0", &id)]), &loader.stack);
    win.push(&page);
}

fn report_view(win: &Window, busy: &Busy, r: &EventReport) -> gtk::Widget {
    let body = widgets::column();
    let server = session::active();
    let read_only = server.as_ref().is_none_or(|s| s.read_only);
    let local = |id: &str| server.as_ref().is_some_and(|s| s.is_local(id));
    let user_row = |title: &str, id: &str| {
        if local(id) {
            let (w, i) = (win.clone(), id.to_string());
            widgets::nav_row(title, Some(id), Some("avatar-default-symbolic"), move || crate::ui::users::user::open(&w, &i))
        } else {
            widgets::row(title, Some(id), Some("avatar-default-symbolic"))
        }
    };
    let g = Group::new(Some(t("Report")));
    g.add(&widgets::row(r.reason.as_deref().unwrap_or(t("No reason given")), Some(&fmt::date_time(r.received_ts)), Some("mail-mark-important-symbolic")));
    if let Some(s) = r.score {
        g.add(&widgets::row(&f("Score {a0}", &[("a0", &s)]), Some(t("From -100 (most offensive) to 0, if the reporter's app set one")), None));
    }
    g.add(&user_row(t("Reported by"), &r.user_id));
    body.append(&g.root);

    let g = Group::new(Some(t("Reported message")));
    g.add(&user_row(t("Sent by"), &r.sender));
    let (w, rid) = (win.clone(), r.room_id.clone());
    g.add(&widgets::nav_row(t("In room"), Some(&r.room_label()), Some("chat-message-new-symbolic"), move || crate::ui::rooms::room::open(&w, &rid)));
    body.append(&g.root);

    let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
    card.add_css_class("ctrl-card");
    card.add_css_class("card-margin");
    let ev = r.event_json.clone();
    let ty = ev.as_ref().and_then(|e| e.s("type"));
    card.append(&widgets::label(ty.as_deref().unwrap_or(t("Event"))));
    let content = ev.as_ref().map(|e| e.o("content").clone()).filter(|c| c.is_object());
    match (content.as_ref().and_then(|c| c.s("body")), &ev) {
        (Some(b), _) => card.append(&gtk::Label::builder().label(b).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).build()),
        (None, None) => card.append(&widgets::text(t("Synapse didn't return the reported event (it may have been deleted)."), &["dim-label"])),
        _ => {}
    }
    if let Some(c) = &content {
        card.append(&gtk::Label::builder().label(parts::pretty(c)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["json"]).build());
    }
    card.append(&gtk::Label::builder().label(&r.event_id).attributes(&parts::no_hyphens()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["json"]).build());
    body.append(&card);

    if !read_only {
        let g = Group::new(Some(t("Handle it"))).with_footer(t("To act on the sender, open their account: shadow-ban, suspend or deactivate are there. To remove the message, a room moderator redacts it in a chat app."));
        if local(&r.sender) {
            let (w, s) = (win.clone(), r.sender.clone());
            g.add(&widgets::nav_row(t("Open the sender's account"), Some(t("Shadow-ban, suspend or deactivate")), Some("avatar-default-symbolic"), move || crate::ui::users::user::open(&w, &s)));
        }
        let (w, busy, id) = (win.clone(), busy.clone(), r.id);
        let row = widgets::button_row(t("Delete report"), Some(t("Remove it from the list once handled")), Some("user-trash-symbolic"), move || {
            let (w2, busy) = (w.clone(), busy.clone());
            widgets::confirm(&w, t("Delete report"), Some(t("The report is removed. Nothing happens to the message or the people involved.")), t("Delete"), true, move || {
                let Some(c) = session::client() else { return };
                let w3 = w2.clone();
                parts::run(&w2, &busy, None, async move { c.delete_event_report(id).await }, move |_| {
                    DIRTY.with(|d| d.set(true));
                    crate::ui::overview::refresh(true);
                    w3.pop();
                });
            });
        });
        parts::danger(&row);
        g.add(&row);
        body.append(&g.root);
    }
    widgets::scroll(&body).upcast()
}
