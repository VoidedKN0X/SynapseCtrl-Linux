// SPDX-License-Identifier: GPL-3.0-only
//! Invites (InvitesScreen.kt): registration tokens with uses, remaining sign-ups and expiry; create,
//! change and delete them, and share a ready-made invite with the server, the token and how to sign
//! up. People can only sign up with a token when registration_requires_token is on in homeserver.yaml.
//! Phosh has no share sheet: the invite is shown with Copy and E-mail buttons instead.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::api::ApiError;
use crate::api::admin::{token_change, RegistrationToken};
use crate::data::session;
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::ui::parts::{self, Busy};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expiry {
    Day,
    Week,
    Month,
    Never,
}

impl Expiry {
    fn days(self) -> Option<i64> {
        match self {
            Expiry::Day => Some(1),
            Expiry::Week => Some(7),
            Expiry::Month => Some(30),
            Expiry::Never => None,
        }
    }
}

/// The ready-made invite for sharing.
fn invite_message(server_name: &str, homeserver_host: Option<String>, tk: &RegistrationToken) -> String {
    let server = match homeserver_host.filter(|h| h != server_name) {
        Some(h) => format!("{server_name} ({h})"),
        None => server_name.to_string(),
    };
    let mut limits = vec![];
    if let Some(e) = tk.expiry_time {
        limits.push(f("The token is valid until {a0}.", &[("a0", &fmt::date_time(e))]));
    }
    if let Some(r) = tk.remaining() {
        limits.push(p("It works for {n} more sign-up.", "It works for {n} more sign-ups.", r, &[]));
    }
    let msg = f(
        "You're invited to my Matrix server, {a0}.\n\nRegistration token: {a1}\n\nHow to sign up:\n1. Install ChatCtrl (from the CtrlF-Droid repo) or any Matrix app, like Element X.\n2. Choose Create account, and enter {a2} as the server.\n3. Pick a username and password, and enter the registration token when asked.",
        &[("a0", &server), ("a1", &tk.token), ("a2", &server_name)],
    );
    if limits.is_empty() { msg } else { format!("{msg}\n\n{}", limits.join(" ")) }
}

/// What the invite's QR code holds: plain text a new user can read after scanning it (Matrix has no
/// standard code for registration tokens; the same two lines as the Android app's).
fn qr_text(server_name: &str, token: &str) -> String {
    format!("Matrix server: {server_name}\nRegistration token: {token}")
}

/// The code as a picture: black and white squares of `scale` pixels with the quiet border of four
/// squares a scanner needs. None when the text is too long for a code.
fn qr_pixels(text: &str, scale: usize) -> Option<(usize, Vec<u8>)> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let n = code.size() as usize;
    let side = (n + 8) * scale;
    let mut px = vec![255u8; side * side];
    for y in 0..n {
        for x in 0..n {
            if code.get_module(x as i32, y as i32) {
                for dy in 0..scale {
                    let row = ((y + 4) * scale + dy) * side + (x + 4) * scale;
                    px[row..row + scale].fill(0);
                }
            }
        }
    }
    Some((side, px))
}

/// The invite as a QR code, for someone standing next to you. Always black on white, whatever the theme.
fn show_qr(win: &Window, text: &str) {
    let d = adw::AlertDialog::new(Some(t("Invite as QR code")), Some(t("Scan it with the new user's phone: it shows the server and the registration token.")));
    if let Some((side, px)) = qr_pixels(text, 6) {
        let tex = gtk::gdk::MemoryTexture::new(side as i32, side as i32, gtk::gdk::MemoryFormat::G8, &gtk::glib::Bytes::from_owned(px), side);
        let pic = gtk::Picture::builder().paintable(&tex).can_shrink(true).content_fit(gtk::ContentFit::Contain).width_request(240).height_request(240).halign(gtk::Align::Center).build();
        pic.update_property(&[gtk::accessible::Property::Label(t("Invite as QR code"))]);
        d.set_extra_child(Some(&pic));
    }
    d.add_responses(&[("close", t("Done"))]);
    d.set_close_response("close");
    d.present(Some(win.widget()));
}

/// Shows the invite with Copy and E-mail (Android's share sheet).
fn share(win: &Window, tk: &RegistrationToken) {
    let Some(s) = session::active() else { return };
    let sn = if s.server_name().is_empty() { s.host() } else { s.server_name() };
    let host = crate::ui::overview::summary_of_active().and_then(|sm| sm.homeserver_host());
    let text = invite_message(&sn, host, tk);
    let l = gtk::Label::builder().label(&text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).build();
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(420).child(&l).build();
    let d = adw::AlertDialog::new(Some(t("Share invite")), None);
    d.set_extra_child(Some(&sc));
    d.add_responses(&[("close", t("Done")), ("qr", t("QR code")), ("mail", t("E-mail")), ("copy", t("Copy"))]);
    d.set_response_appearance("copy", adw::ResponseAppearance::Suggested);
    d.set_close_response("close");
    let (w, txt) = (win.clone(), text.clone());
    let qr_text = qr_text(&sn, &tk.token);
    d.connect_response(None, move |_, r| match r {
        "qr" => show_qr(&w, &qr_text),
        "copy" => widgets::copy_secret(&w, &txt),
        "mail" => {
            let body: String = url::form_urlencoded::byte_serialize(txt.as_bytes()).collect::<String>().replace('+', "%20");
            widgets::open_url(&w, &format!("mailto:?body={body}"));
        }
        _ => {}
    });
    d.present(Some(win.widget()));
}

pub fn open(win: &Window, create_on_open: bool) {
    let busy = Busy::default();
    let holder: Rc<RefCell<Option<Rc<Loader<Vec<RegistrationToken>>>>>> = Rc::new(RefCell::new(None));
    let reload: Rc<dyn Fn()> = {
        let h = holder.clone();
        Rc::new(move || {
            let l = h.borrow().clone();
            if let Some(l) = &l {
                l.reload();
            }
        })
    };
    let w = win.clone();
    let (b2, r2) = (busy.clone(), reload.clone());
    let loader = Loader::new(
        || {
            let c = session::client();
            async move { Ok(c.ok_or(ApiError::Locked)?.registration_tokens().await?) }
        },
        move |list: Vec<RegistrationToken>| content(&w, &b2, &r2, &list),
    );
    holder.replace(Some(loader.clone()));
    let (page, header) = widgets::page(t("Invites"), &loader.stack);
    if !session::read_only() {
        let (w, busy, r) = (win.clone(), busy.clone(), reload.clone());
        header.pack_end(&widgets::icon_button("list-add-symbolic", t("New registration token"), move |_| token_dialog(&w, &busy, &r, None)));
    }
    win.push(&page);
    // The New invite shortcut opens the form at once; a token is only made after you confirm it.
    if create_on_open && !session::read_only() {
        token_dialog(win, &busy, &reload, None);
    }
}

fn content(win: &Window, busy: &Busy, reload: &Rc<dyn Fn()>, list: &[RegistrationToken]) -> gtk::Widget {
    let body = widgets::column();
    let read_only = session::read_only();
    let now = fmt::now_ms();
    let (valid, used): (Vec<_>, Vec<_>) = list.iter().cloned().partition(|t| t.is_valid(now));
    if !read_only {
        let (w, b, r) = (win.clone(), busy.clone(), reload.clone());
        let cta = widgets::cta(t("Invite someone"), Some("send-to-symbolic"), move |_| token_dialog(&w, &b, &r, None));
        cta.set_margin_start(12);
        cta.set_margin_end(12);
        cta.set_margin_top(8);
        body.append(&cta);
    }
    let g = Group::new(Some(t("Registration tokens"))).with_footer(if read_only {
        t("People can only sign up with a token when registration_requires_token is on in homeserver.yaml (with enable_registration).")
    } else {
        t("People can only sign up with a token when registration_requires_token is on in homeserver.yaml (with enable_registration). Tap a token to change or delete it.")
    });
    if valid.is_empty() {
        g.add(&widgets::row(t("No valid tokens"), None, Some("dialog-password-symbolic")));
    }
    for tk in &valid {
        g.add(&token_row(win, busy, reload, tk, true, read_only));
    }
    body.append(&g.root);
    if !used.is_empty() {
        let g = Group::new(Some(t("Expired or used up")));
        for tk in &used {
            g.add(&token_row(win, busy, reload, tk, false, read_only));
        }
        body.append(&g.root);
    }
    widgets::scroll(&body).upcast()
}

fn token_row(win: &Window, busy: &Busy, reload: &Rc<dyn Fn()>, tk: &RegistrationToken, shareable: bool, read_only: bool) -> adw::ActionRow {
    let uses = match tk.remaining() {
        None => f("Used {a0} times · no limit", &[("a0", &tk.completed)]),
        Some(left) => f("Used {a0} of {a1} · {a2} left", &[("a0", &tk.completed), ("a1", &tk.uses_allowed.unwrap_or(0)), ("a2", &left)]),
    };
    let expiry = match tk.expiry_time {
        Some(e) if e > fmt::now_ms() => f("Valid until {a0}", &[("a0", &fmt::date_time(e))]),
        Some(e) => f("Expired on {a0}", &[("a0", &fmt::date(e))]),
        None => t("Never expires").to_string(),
    };
    let mut sub = format!("{uses}\n{expiry}");
    if tk.pending > 0 {
        sub.push('\n');
        sub.push_str(&f("{a0} sign-ups in progress", &[("a0", &tk.pending)]));
    }
    let r = widgets::row(&tk.token, Some(&sub), Some("dialog-password-symbolic"));
    r.add_css_class("mono-title");
    parts::tint(&r, if shareable { "ok" } else { "" });
    if shareable {
        let (w, tk2) = (win.clone(), tk.clone());
        let b = gtk::Button::builder().icon_name("send-to-symbolic").tooltip_text(t("Share invite")).css_classes(["flat"]).valign(gtk::Align::Center).build();
        b.connect_clicked(move |_| share(&w, &tk2));
        r.add_suffix(&b);
    }
    if !read_only {
        r.set_activatable(true);
        let (w, b, rl, tk2) = (win.clone(), busy.clone(), reload.clone(), tk.clone());
        r.connect_activated(move |_| token_dialog(&w, &b, &rl, Some(tk2.clone())));
    }
    r
}

fn token_ok(s: &str) -> bool {
    s.is_empty() || (s.chars().count() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._~-".contains(c)))
}

fn token_dialog(win: &Window, busy: &Busy, reload: &Rc<dyn Fn()>, existing: Option<RegistrationToken>) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let custom = existing.is_none().then(|| {
        let (fb, e) = parts::field(t("Token (optional)"), "");
        e.set_input_hints(gtk::InputHints::NO_SPELLCHECK);
        b.append(&fb);
        let hint = widgets::text(t("Leave empty for a random one. Letters, digits and . _ ~ -, up to 64"), &["caption", "dim-label"]);
        b.append(&hint);
        (e, hint)
    });
    let (fu, uses) = parts::field(t("How many sign-ups"), &existing.as_ref().map(|e| e.uses_allowed.map(|u| u.to_string()).unwrap_or_default()).unwrap_or_else(|| "1".into()));
    uses.set_input_purpose(gtk::InputPurpose::Digits);
    b.append(&fu);
    b.append(&widgets::text(t("Empty for no limit"), &["caption", "dim-label"]));
    let expiry = Rc::new(Cell::new(if existing.as_ref().is_some_and(|e| e.expiry_time.is_none()) { Expiry::Never } else { Expiry::Week }));
    let keep = Rc::new(Cell::new(existing.as_ref().and_then(|e| e.expiry_time).is_some()));
    let exp_holder = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&exp_holder);
    let fill_expiry: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let on_expiry: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let fe: Rc<dyn Fn()> = {
        let (exp_holder, expiry, keep, existing, fill_expiry, on_expiry) = (exp_holder.clone(), expiry.clone(), keep.clone(), existing.clone(), fill_expiry.clone(), on_expiry.clone());
        Rc::new(move || {
            while let Some(c) = exp_holder.first_child() {
                exp_holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            if let (true, Some(until)) = (keep.get(), existing.as_ref().and_then(|e| e.expiry_time)) {
                exp_holder.append(&gtk::Label::builder().label(t("Valid until")).xalign(0.0).css_classes(["caption", "dim-label"]).build());
                let btn = gtk::Button::builder().label(fmt::date_time(until)).halign(gtk::Align::Start).build();
                let (keep, fill, oe) = (keep.clone(), fill_expiry.clone(), on_expiry.clone());
                btn.connect_clicked(move |_| {
                    keep.set(false);
                    for f in [fill.borrow().clone(), oe.borrow().clone()].into_iter().flatten() {
                        f();
                    }
                });
                exp_holder.append(&btn);
            } else {
                exp_holder.append(&gtk::Label::builder().label(t("Valid for")).xalign(0.0).css_classes(["caption", "dim-label"]).build());
                let (ex, oe) = (expiry.clone(), on_expiry.clone());
                exp_holder.append(&widgets::chips(vec![(Expiry::Day, t("1 day").to_string()), (Expiry::Week, t("1 week").into()), (Expiry::Month, t("30 days").into()), (Expiry::Never, t("No end date").into())], Some(expiry.get()), move |v| {
                    ex.set(v);
                    if let Some(f) = oe.borrow().clone() {
                        f();
                    }
                }));
            }
        })
    };
    fill_expiry.replace(Some(fe.clone()));
    fe();
    let title = existing.as_ref().map(|e| e.token.clone()).unwrap_or_else(|| t("New registration token").into());
    let d = parts::form_dialog(win, &title, None, &b, if existing.is_none() { t("Create and share") } else { t("Save") }, false);
    if let Some(ex) = existing.clone() {
        let del = gtk::Button::builder().label(t("Delete token")).css_classes(["flat", "error-text"]).halign(gtk::Align::Start).build();
        let (w, busy, rl, d2) = (win.clone(), busy.clone(), reload.clone(), d.clone());
        del.connect_clicked(move |_| {
            d2.close();
            let (w2, busy, rl, tok) = (w.clone(), busy.clone(), rl.clone(), ex.token.clone());
            widgets::confirm(&w, &f("Delete {a0}?", &[("a0", &ex.token)]), Some(t("Nobody can sign up with it any more. Accounts already made with it stay.")), t("Delete"), true, move || {
                let Some(c) = session::client() else { return };
                let (tok, rl) = (tok.clone(), rl.clone());
                parts::run(&w2, &busy, Some(t("Deleted").to_string()), async move { c.delete_registration_token(&tok).await }, move |_| rl());
            });
        });
        b.append(&del);
    }
    let validate = {
        let (d, custom, uses, existing, expiry, keep) = (d.clone(), custom.clone(), uses.clone(), existing.clone(), expiry.clone(), keep.clone());
        move || {
            let tok_ok = custom.as_ref().is_none_or(|(e, hint)| {
                let ok = token_ok(e.text().trim());
                hint.set_label(if ok { t("Leave empty for a random one. Letters, digits and . _ ~ -, up to 64") } else { t("Only letters, digits and . _ ~ -, up to 64 characters") });
                if ok { hint.remove_css_class("error-text") } else { hint.add_css_class("error-text") }
                ok
            });
            let u = uses.text().trim().to_string();
            let uses_ok = parts::mark(&uses, u.is_empty() || u.parse::<i64>().is_ok_and(|n| n > 0));
            // Nothing changed on a token that is there: nothing to send.
            let changed = existing.as_ref().is_none_or(|e| {
                let same_end = keep.get() || (e.expiry_time.is_none() && expiry.get() == Expiry::Never);
                u.parse::<i64>().ok() != e.uses_allowed || !same_end
            });
            d.set_response_enabled("ok", tok_ok && uses_ok && changed);
        }
    };
    validate();
    {
        let v = validate.clone();
        on_expiry.replace(Some(Rc::new(v)));
        // (Both hold the window they're in.)
        let slots = [fill_expiry.clone(), on_expiry.clone()];
        crate::ui::release::on_close(&b, move || slots.iter().for_each(|s| drop(s.take())));
    }
    if let Some((e, _)) = &custom {
        let v = validate.clone();
        e.connect_changed(move |_| v());
    }
    {
        let v = validate.clone();
        uses.connect_changed(move |_| v());
    }
    let (w, busy, rl) = (win.clone(), busy.clone(), reload.clone());
    d.connect_response(Some("ok"), move |_, _| {
        let Some(c) = session::client() else { return };
        let uses_n = uses.text().trim().parse::<i64>().ok();
        let expiry_ms = match (keep.get(), existing.as_ref().and_then(|e| e.expiry_time)) {
            (true, Some(e)) => Some(e),
            _ => expiry.get().days().map(|d| fmt::now_ms() + d * 86_400_000),
        };
        let rl = rl.clone();
        match &existing {
            Some(ex) => {
                let (tok, change) = (ex.token.clone(), token_change(ex, uses_n, expiry_ms));
                parts::run(&w, &busy, Some(t("Saved").to_string()), async move { c.update_registration_token(&tok, change).await }, move |_| rl());
            }
            None => {
                let token = custom.as_ref().map(|(e, _)| e.text().trim().to_string()).filter(|s| !s.is_empty());
                let w2 = w.clone();
                parts::run(&w, &busy, None, async move { c.create_registration_token(token, uses_n, expiry_ms).await }, move |tk| {
                    rl();
                    share(&w2, &tk);
                });
            }
        }
    });
    d.present(Some(win.widget()));
}


#[cfg(test)]
mod qr_tests {
    use super::*;

    #[test]
    fn the_code_holds_server_and_token_and_has_its_border() {
        let text = qr_text("example.org", "abcd-EFGH_1234");
        assert_eq!(text, "Matrix server: example.org\nRegistration token: abcd-EFGH_1234");
        let (side, px) = qr_pixels(&text, 3).unwrap();
        assert_eq!(px.len(), side * side);
        assert_eq!(side % 3, 0);
        // Four white squares all round, and a finder pattern's black corner just inside.
        assert!(px[..side * 12].iter().all(|p| *p == 255));
        assert!((0..side).all(|y| px[y * side..y * side + 12].iter().all(|p| *p == 255)));
        assert_eq!(px[12 * side + 12], 0);
        // Far too long for a code: no picture instead of a panic.
        assert!(qr_pixels(&"x".repeat(8000), 3).is_none());
    }
}
