// SPDX-License-Identifier: GPL-3.0-only
//! Server notices (ServerNoticeScreen.kt): POST /_synapse/admin/v1/send_server_notice to one user, or
//! to every active local user one by one, with a preview. Synapse only accepts it when server_notices
//! is set up in homeserver.yaml; otherwise its error is shown.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::admin::{NotAUser, UserOrder, local_user_id};
use crate::api::ApiError;
use crate::data::session;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub fn open(win: &Window, initial_user: &str) {
    let body = widgets::column();
    let server_name = session::active().map(|s| s.server_name()).unwrap_or_default();
    let intro = widgets::text(t("A server notice arrives as a message from your server in a special room the user can't leave or reply to. Good for maintenance announcements."), &["dim-label"]);
    intro.set_margin_start(20);
    intro.set_margin_end(20);
    intro.set_margin_top(8);
    body.append(&intro);
    let everyone = Rc::new(Cell::new(false));
    let to_group = Group::new(None);
    let to = widgets::entry_row(t("To"), initial_user);
    to.set_input_hints(gtk::InputHints::NO_SPELLCHECK);
    to_group.add(&to);
    let refresh_slot: Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(std::cell::RefCell::new(None));
    let chips = {
        let (ev, tg, slot) = (everyone.clone(), to_group.clone(), refresh_slot.clone());
        widgets::chips(vec![(false, t("One user").to_string()), (true, t("Everyone").into())], Some(false), move |v| {
            ev.set(v);
            tg.set_visible(!v);
            if let Some(r) = slot.borrow().clone() {
                r();
            }
        })
    };
    body.append(&chips);
    body.append(&to_group.root);
    let msg_label = widgets::label(t("Message"));
    msg_label.add_css_class("group-title");
    body.append(&msg_label);
    let tv = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).height_request(120).css_classes(["card"]).build();
    tv.set_margin_start(12);
    tv.set_margin_end(12);
    widgets::follows_cursor(&tv);
    body.append(&tv);
    let preview = gtk::Box::new(gtk::Orientation::Vertical, 4);
    preview.add_css_class("ctrl-card");
    preview.add_css_class("card-margin");
    preview.set_margin_top(12);
    preview.append(&widgets::label(t("Preview")));
    preview.append(&widgets::text(t("From your server's notice account"), &["caption", "dim-label"]));
    let preview_text = widgets::text("", &[]);
    preview.append(&preview_text);
    preview.set_visible(false);
    body.append(&preview);
    let progress = widgets::text("", &["caption", "dim-label"]);
    progress.set_margin_start(20);
    progress.set_visible(false);
    body.append(&progress);
    let send = widgets::cta(t("Send notice"), Some("mail-send-symbolic"), |_| {});
    send.set_margin_start(12);
    send.set_margin_end(12);
    send.set_margin_top(14);
    body.append(&send);
    let foot = widgets::text(t("Synapse only sends notices when server_notices is set up in homeserver.yaml (system_mxid_localpart and a room name). If it isn't, you'll see Synapse's error. Everyone means every active local user except bots and bridges, one notice each."), &["caption", "dim-label"]);
    foot.set_margin_start(20);
    foot.set_margin_end(20);
    foot.set_margin_top(10);
    body.append(&foot);

    let busy = Rc::new(Cell::new(false));
    let target = {
        let (to, ev, sn) = (to.clone(), everyone.clone(), server_name.clone());
        move || -> Option<Result<String, NotAUser>> {
            let u = to.text().trim().to_string();
            (!ev.get() && !u.is_empty()).then(|| local_user_id(&u, &sn))
        }
    };
    let text = {
        let tv = tv.clone();
        move || {
            let b = tv.buffer();
            b.text(&b.start_iter(), &b.end_iter(), false).to_string()
        }
    };
    let refresh = {
        let (to_group, target, text, send, preview, preview_text, everyone, busy, to, server_name) = (to_group.clone(), target.clone(), text.clone(), send.clone(), preview.clone(), preview_text.clone(), everyone.clone(), busy.clone(), to.clone(), server_name.clone());
        Rc::new(move || {
            let tx = text();
            let tg = target();
            let right = !matches!(tg, Some(Err(_)));
            if right { to.remove_css_class("error") } else { to.add_css_class("error") }
            to.upcast_ref::<gtk::Widget>().update_state(&[gtk::accessible::State::Invalid(if right { gtk::AccessibleInvalidState::False } else { gtk::AccessibleInvalidState::True })]);
            to_group.set_footer(Some(&match &tg {
                Some(Ok(id)) => f("Goes to {a0}", &[("a0", id)]),
                Some(Err(NotAUser::Name)) => t("No user can have this name. Write it like alex or @alex:example.org, without spaces.").to_string(),
                Some(Err(NotAUser::Server)) => f("Only users of {a0} can get a notice.", &[("a0", &server_name)]),
                None => t("alex or @alex:example.org").to_string(),
            }));
            preview.set_visible(!tx.trim().is_empty());
            preview_text.set_label(&tx);
            send.set_sensitive(!tx.trim().is_empty() && (everyone.get() || matches!(tg, Some(Ok(_)))) && !busy.get() && !session::read_only());
        })
    };
    refresh();
    {
        let r = refresh.clone();
        to.connect_changed(move |_| r());
    }
    {
        let r = refresh.clone();
        // The buffer isn't a widget (release.rs doesn't drop its handlers): drop them with the view.
        crate::ui::release::on_close(&tv, { let b: gtk::glib::Object = tv.buffer().upcast(); move || unsafe { gtk::glib::gobject_ffi::g_signal_handlers_destroy(b.as_ptr()) } });
        tv.buffer().connect_changed(move |_| r());
    }
    let r: Rc<dyn Fn()> = refresh.clone();
    refresh_slot.replace(Some(r));
    {
        let (w, target, text, everyone, busy, progress, tv, refresh) = (win.clone(), target.clone(), text.clone(), everyone.clone(), busy.clone(), progress.clone(), tv.clone(), refresh.clone());
        send.connect_clicked(move |_| {
            let message = text().trim().to_string();
            let tg = target().and_then(Result::ok);
            if tg.is_none() && !everyone.get() {
                return;
            }
            let title = if everyone.get() { t("Send this notice to everyone?").to_string() } else { f("Send this notice to {a0}?", &[("a0", &tg.clone().unwrap_or_default())]) };
            let (w2, busy, progress, tv, refresh) = (w.clone(), busy.clone(), progress.clone(), tv.clone(), refresh.clone());
            let shown = message.clone();
            widgets::confirm(&w, &title, Some(&shown), t("Send notice"), false, move || {
                let Some(c) = session::client() else { return };
                if busy.replace(true) {
                    return;
                }
                refresh();
                let (w3, busy, progress, tv, refresh, msg, tg) = (w2.clone(), busy.clone(), progress.clone(), tv.clone(), refresh.clone(), message.clone(), tg.clone());
                let host = c.server().host();
                rt::spawn_local(async move {
                    let result: Result<String, ApiError> = match tg {
                        Some(uid) => {
                            let (c2, u2, m2) = (c.clone(), uid.clone(), msg.clone());
                            match rt::run(async move { c2.send_server_notice(&u2, &m2).await }).await {
                                Err(ApiError::NoAnswer) => {
                                    // (The text stays.)
                                    busy.set(false);
                                    w3.toast(&f("{a0} gave no answer, so it isn't known whether the notice was sent. The user may have got it.", &[("a0", &host)]));
                                    return refresh();
                                }
                                r => r.map(|_| f("Notice sent to {a0}", &[("a0", &uid)])),
                            }
                        }
                        None => {
                            // Every active local user, one notice each.
                            let c2 = c.clone();
                            let all = rt::run(async move {
                                let mut all = vec![];
                                let mut from = None;
                                loop {
                                    let page = c2.users(from, 100, None, Some(false), None, Some(false), UserOrder::Name, false).await?;
                                    all.extend(page.users.into_iter().filter(|u| u.user_type.as_deref() != Some("bot") && u.appservice_id.is_none()).map(|u| u.name));
                                    from = page.next_token;
                                    if from.is_none() {
                                        break;
                                    }
                                }
                                Ok::<_, ApiError>(all)
                            })
                            .await;
                            match all {
                                Err(e) => Err(e),
                                Ok(all) => {
                                    let (mut sent, mut unknown, mut first_err) = (0, 0, None);
                                    let mut fatal = None;
                                    progress.set_visible(true);
                                    for (i, id) in all.iter().enumerate() {
                                        progress.set_label(&f("Sending {a0} of {a1}…", &[("a0", &(i + 1)), ("a1", &all.len())]));
                                        let (c3, id2, m3) = (c.clone(), id.clone(), msg.clone());
                                        match rt::run(async move { c3.send_server_notice(&id2, &m3).await }).await {
                                            Ok(()) => sent += 1,
                                            // Sent again it could arrive twice.
                                            Err(ApiError::NoAnswer) => unknown += 1,
                                            Err(e) => {
                                                // Server notices not enabled: every other one would fail the same way.
                                                if i == 0 {
                                                    fatal = Some(e);
                                                    break;
                                                }
                                                first_err.get_or_insert(e);
                                            }
                                        }
                                    }
                                    progress.set_visible(false);
                                    let mut rest = vec![];
                                    if unknown > 0 {
                                        rest.push(p("{n} user may have got it: the server gave no answer.", "{n} users may have got it: the server gave no answer.", unknown, &[]));
                                    }
                                    rest.extend(first_err.map(|e| crate::ui::util::error_message(&e, &host)));
                                    match fatal {
                                        Some(e) => Err(e),
                                        None if rest.is_empty() => Ok(f("Notice sent to {a0} users", &[("a0", &sent)])),
                                        None => Ok(f("Sent to {a0} of {a1} users. {a2}", &[("a0", &sent), ("a1", &all.len()), ("a2", &rest.join(" "))])),
                                    }
                                }
                            }
                        }
                    };
                    busy.set(false);
                    match result {
                        Ok(m) => {
                            w3.toast(&m);
                            tv.buffer().set_text("");
                        }
                        Err(e) => w3.toast(&crate::ui::util::humanize(&anyhow::Error::new(e))),
                    }
                    refresh();
                });
            });
        });
    }
    let (page, _) = widgets::page(t("Server notice"), &widgets::scroll(&body));
    win.push(&page);
}
