// SPDX-License-Identifier: GPL-3.0-only
//! SynapseCtrl's own building blocks (Common.kt, ConnectionBanner.kt, Confirm.kt): tab titles with
//! square buttons, the connection banner, avatars with thumbnails from the server, tags, stat tiles,
//! paged lists with "Load more", the typed confirmation for what can't be undone, and running a
//! change with a message afterwards.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::ApiError;
use crate::data::session;
use crate::i18n::t;
use crate::rt;
use crate::ui::widgets;
use crate::ui::window::Window;

// ---------------------------------------------------------------- titles and buttons

/// A square header-style button with an icon (CtrlSquareButton).
pub fn square_button(icon: &str, tooltip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    b.connect_clicked(move |_| on());
    b
}

/// The big title of a tab with optional square buttons on the right (TabTitle).
pub fn tab_title(text: &str, buttons: &[gtk::Widget]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let l = widgets::tab_title(text);
    l.set_hexpand(true);
    b.append(&l);
    // (Its margins, the row's, and the buttons beside it.)
    let mut beside = 60;
    for w in buttons {
        b.append(w);
        beside += 8 + w.measure(gtk::Orientation::Horizontal, -1).0;
    }
    crate::ui::fit::number(&l, beside);
    b.set_margin_end(20);
    b
}

/// For a label with an ID or an address: broken over two lines, no hyphen that isn't in it.
pub fn no_hyphens() -> gtk::pango::AttrList {
    let a = gtk::pango::AttrList::new();
    a.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    a
}

/// A muted mono line with a count ("12 users").
pub fn count_line(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).wrap(true).css_classes(["count-line"]).build()
}

/// A short status tag: ADMIN, DEACTIVATED, SHADOW-BANNED. `kind`: "", "critical", "warn", "muted".
pub fn tag(text: &str, kind: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text.to_uppercase()).css_classes(["tag-label"]).valign(gtk::Align::Center).build();
    if !kind.is_empty() {
        l.add_css_class(kind);
    }
    l
}

/// A number with a label (StatTile).
pub fn stat_tile(label: &str, value: &str, sub: Option<&str>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.add_css_class("stat-tile");
    b.set_hexpand(true);
    let wrapping = |text: &str, classes: &[&str]| gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(classes.to_vec()).build();
    let name = widgets::label(label);
    name.set_wrap(true);
    name.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    name.set_ellipsize(gtk::pango::EllipsizeMode::None);
    b.append(&name);
    // A long value ("652,3 GB") is set smaller, and takes a second line where even that is too wide.
    b.append(&wrapping(value, if value.chars().count() > 5 { &["stat-metric", "long"] } else { &["stat-metric"] }));
    if let Some(s) = sub {
        b.append(&wrapping(s, &["caption", "dim-label"]));
    }
    b
}

/// A search field under the tab title.
pub fn search_entry(placeholder: &str) -> gtk::SearchEntry {
    let e = gtk::SearchEntry::builder().placeholder_text(placeholder).css_classes(["search-entry"]).build();
    crate::ui::hint::fits(&e);
    e
}

/// A row in a flat list (users, rooms, events): a top divider and padding, tappable when `on` is given.
pub fn list_row(content: &impl IsA<gtk::Widget>, on: Option<Rc<dyn Fn()>>) -> gtk::ListBoxRow {
    let r = gtk::ListBoxRow::builder().child(content).activatable(on.is_some()).build();
    r.add_css_class("list-row");
    if let Some(f) = on {
        // flat_list calls it when the row is tapped.
        unsafe { r.set_data::<Rc<dyn Fn()>>("on-activate", f) };
    }
    r
}

/// A flat list that rows from [list_row] go into.
pub fn flat_list() -> gtk::ListBox {
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["list-flat"]).build();
    l.connect_row_activated(|_, r| {
        let f = unsafe { r.data::<Rc<dyn Fn()>>("on-activate").map(|p| p.as_ref().clone()) };
        if let Some(f) = f {
            f();
        }
    });
    l
}

/// Sets a row's icon colour: "ok", "warn", "critical" or "" (muted).
pub fn tint(row: &adw::ActionRow, kind: &str) {
    let mut c = row.first_child();
    // The prefix image added by widgets::row is the first image in the row.
    fn find(w: &gtk::Widget) -> Option<gtk::Image> {
        if let Some(i) = w.downcast_ref::<gtk::Image>() {
            return Some(i.clone());
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(i) = find(&ch) {
                return Some(i);
            }
            c = ch.next_sibling();
        }
        None
    }
    while let Some(ch) = c {
        if let Some(i) = find(&ch) {
            if !kind.is_empty() {
                i.remove_css_class("dim-label");
                i.add_css_class(&format!("{kind}-icon"));
            }
            return;
        }
        c = ch.next_sibling();
    }
}

/// A row in red: destructive actions.
pub fn danger(row: &adw::ActionRow) {
    row.add_css_class("error-text");
}

// ---------------------------------------------------------------- avatars

thread_local! {
    static AVATARS: RefCell<HashMap<String, gtk::gdk::Texture>> = RefCell::new(HashMap::new());
    static MISSING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// A Matrix server name (host, IPv4, [IPv6], optional port) and a media ID ([A-Za-z0-9_-]).
fn valid_mxc(server: &str, media: &str) -> bool {
    let (host, port) = if let Some(rest) = server.strip_prefix('[') {
        let Some((ip, after)) = rest.split_once(']') else { return false };
        if ip.is_empty() || !ip.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
            return false;
        }
        match after {
            "" => ("ok", None),
            p => match p.strip_prefix(':') {
                Some(p) => ("ok", Some(p)),
                None => return false,
            },
        }
    } else {
        match server.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (server, None),
        }
    };
    let host_ok = host == "ok" && server.starts_with('[') || {
        let h = host.strip_suffix('.').unwrap_or(host);
        !h.is_empty() && h.split('.').all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    };
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.chars().all(|c| c.is_ascii_digit()));
    host_ok && port_ok && !media.is_empty() && media.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A rounded avatar: the mxc:// picture when there is one (a 96 px thumbnail through the authenticated
/// media API, with the same token, pin and address as every other request; kept in memory only),
/// otherwise the first letter of `label`.
pub fn avatar(mxc: Option<&str>, label: &str, size: i32) -> gtk::Widget {
    let frame = gtk::Overlay::builder().width_request(size).height_request(size).valign(gtk::Align::Center).halign(gtk::Align::Center).overflow(gtk::Overflow::Hidden).build();
    frame.add_css_class("avatar-tile");
    let letter = label.trim().trim_start_matches(['@', '#', '!']).chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    let l = gtk::Label::builder().label(&letter).build();
    l.set_attributes(Some(&{
        let a = gtk::pango::AttrList::new();
        a.insert(gtk::pango::AttrSize::new_size_absolute((size as f64 * 0.4 * gtk::pango::SCALE as f64) as i32));
        a
    }));
    frame.set_child(Some(&l));
    let Some(uri) = mxc.and_then(|m| m.strip_prefix("mxc://")).map(str::to_string) else { return frame.upcast() };
    let Some((server, media)) = uri.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())) else { return frame.upcast() };
    // The address comes from profiles and room state other people set: only a real server name and
    // media ID is ever put into a request that carries the admin token.
    if !valid_mxc(&server, &media) {
        return frame.upcast();
    }
    let show = {
        let frame = frame.clone();
        move |tex: &gtk::gdk::Texture| {
            let p = gtk::Picture::for_paintable(tex);
            p.set_content_fit(gtk::ContentFit::Cover);
            p.set_size_request(size, size);
            frame.add_overlay(&p);
        }
    };
    if let Some(tex) = AVATARS.with(|a| a.borrow().get(&uri).cloned()) {
        show(&tex);
        return frame.upcast();
    }
    if MISSING.with(|m| m.borrow().contains(&uri)) {
        return frame.upcast();
    }
    let Some(c) = session::client() else { return frame.upcast() };
    rt::spawn_local(async move {
        let q = vec![("width".to_string(), "96".to_string()), ("height".to_string(), "96".to_string()), ("method".to_string(), "crop".to_string())];
        let (s2, m2) = (server.clone(), media.clone());
        // At most 6 thumbnails at a time (a long user or room list never opens hundreds of requests).
        static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
        let r = rt::run(async move {
            let _turn = GATE.acquire().await;
            let bytes = c.bytes(&["thumbnail", &s2, &m2], &q, 512_000).await?;
            // (Opened here as well, so that a long list never waits for a picture.)
            Ok::<_, ApiError>(tokio::task::spawn_blocking(move || {
                let b = bytes.filter(|b| crate::picsize::sent_opens(b))?;
                gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok()
            }).await.ok().flatten())
        })
        .await;
        match r {
            // The network failed, which says nothing about the picture: try again next time.
            Err(_) => {}
            Ok(tex) => match tex {
                Some(tex) => {
                    AVATARS.with(|a| a.borrow_mut().insert(uri.clone(), tex.clone()));
                    show(&tex);
                }
                None => {
                    MISSING.with(|m| m.borrow_mut().insert(uri));
                }
            },
        }
    });
    frame.upcast()
}

// ---------------------------------------------------------------- the connection banner

/// Shown on the tabs when the active server can't be used right now (ConnectionBanner): unreachable,
/// a changed certificate, a rejected token. Offers the one action that fixes it, and Retry. It is the first thing
/// in the page's list and scrolls with it, so that it doesn't take the page when there is little height.
pub fn connection_banner(win: &Window) -> gtk::Box {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let fill = {
        let (holder, win) = (holder.clone(), win.clone());
        move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            let (Some(server), Some(error)) = (session::active(), session::connection().error) else { return };
            if matches!(error, ApiError::Locked) {
                return;
            }
            let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
            b.add_css_class("banner");
            b.add_css_class("error");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let icon = gtk::Image::from_icon_name("network-offline-symbolic");
            icon.set_valign(gtk::Align::Start);
            row.append(&icon);
            let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
            texts.append(&gtk::Label::builder().label(t("Connection problem")).xalign(0.0).css_classes(["heading"]).build());
            texts.append(&gtk::Label::builder().label(crate::ui::util::error_message(&error, &server.host())).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).build());
            texts.set_hexpand(true);
            row.append(&texts);
            b.append(&row);
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            buttons.set_halign(gtk::Align::End);
            let needs_setup = matches!(error, ApiError::PinMismatch | ApiError::Unauthorized(_) | ApiError::LoginGone | ApiError::UntrustedCertificate | ApiError::Redirect(_) | ApiError::CleartextRefused | ApiError::NotAdmin | ApiError::AdminApiUnavailable(_));
            if needs_setup {
                let label = match error {
                    ApiError::PinMismatch | ApiError::UntrustedCertificate => t("Check again"),
                    ApiError::Unauthorized(_) | ApiError::LoginGone => t("Sign in again"),
                    _ => t("Change address or sign-in"),
                };
                let btn = banner_button(label);
                let (w, id) = (win.clone(), server.id.clone());
                btn.connect_clicked(move |_| crate::ui::setup::open_edit(&w, &id));
                buttons.append(&btn);
            }
            let retry = banner_button(t("Retry"));
            retry.connect_clicked(|_| {
                // (Perhaps only the keyring is silent: it may show its password question again.)
                crate::data::guard::ask_again();
                session::refresh_status();
            });
            buttons.append(&retry);
            b.append(&buttons);
            holder.append(&b);
        }
    };
    fill();
    let (f2, h, w) = (fill.clone(), holder.downgrade(), win.clone());
    session::watch_connection(&holder, move || {
        let Some(h) = h.upgrade() else { return };
        let tall = h.height();
        f2();
        scrolled_past(&h, tall);
        say_out_of_sight(&h, &w);
    });
    let w = win.clone();
    holder.connect_map(move |h| say_out_of_sight(h, &w));
    holder
}

/// A banner came or went above what is being read: that stays where it is.
fn scrolled_past(slot: &gtk::Box, before: i32) {
    let Some(sc) = slot.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() else { return };
    if (before > 0) == slot.first_child().is_some() || !slot.is_mapped() || sc.vadjustment().value() < 1.0 {
        return;
    }
    let left = Cell::new(20);
    sc.add_tick_callback(glib::clone!(#[weak] slot, #[upgrade_or] glib::ControlFlow::Break, move |sc, _| {
        let grown = slot.height() - before;
        left.set(left.get() - 1);
        if slot.root().is_none() || left.get() == 0 {
            return glib::ControlFlow::Break;
        }
        if grown == 0 {
            return glib::ControlFlow::Continue;
        }
        let a = sc.vadjustment();
        a.set_value((a.value() + f64::from(grown)).max(0.0));
        glib::ControlFlow::Break
    }));
}

thread_local! {
    /// The message below was shown since the connection went.
    static SAID: Cell<bool> = const { Cell::new(false) };
}

/// Scrolled down, the connection banner can't be seen: a short message says it then, once each time the connection goes.
fn say_out_of_sight(holder: &gtk::Box, win: &Window) {
    if holder.first_child().is_none() {
        // (While it is tried again there is no error either.)
        if !session::connection().loading {
            SAID.set(false);
        }
        return;
    }
    let Some(sc) = holder.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() else { return };
    if holder.is_mapped() && sc.vadjustment().value() >= 1.0 && !SAID.replace(true) {
        win.toast(t("Connection problem"));
    }
}

/// A banner action whose label wraps, so two of them fit a phone's width in every language.
fn banner_button(label: &str) -> gtk::Button {
    let l = gtk::Label::builder().label(label).wrap(true).justify(gtk::Justification::Center).build();
    gtk::Button::builder().child(&l).css_classes(["flat"]).build()
}

// ---------------------------------------------------------------- running changes

/// One change at a time per screen (ScreenActions.busy).
#[derive(Clone, Default)]
pub struct Busy(Rc<Cell<bool>>);

impl Busy {
    pub fn get(&self) -> bool {
        self.0.get()
    }
}

/// Runs a change for a screen: one at a time, `success` as a toast when it worked (if given), then
/// `after` with the result; Synapse's error in words the user can act on when it didn't.
pub fn run<T: Send + 'static>(win: &Window, busy: &Busy, success: Option<String>, fut: impl Future<Output = Result<T, ApiError>> + Send + 'static, after: impl FnOnce(T) + 'static) {
    if busy.0.replace(true) {
        return;
    }
    let (w, b) = (win.clone(), busy.clone());
    rt::spawn_local(async move {
        let r = rt::run(fut).await;
        b.0.set(false);
        match r {
            Ok(v) => {
                if let Some(s) = success {
                    w.toast(&s);
                }
                after(v);
            }
            Err(e) => {
                let e = anyhow::Error::new(e);
                session::report_error(&e);
                w.toast(&crate::ui::util::humanize(&e));
            }
        }
    });
}

// ---------------------------------------------------------------- confirmations

/// The confirmation for actions that can't be undone (TypedConfirmDialog): says what will happen,
/// and only allows the action once `expected` (a user or room ID, or the server name) is typed
/// exactly. `extra` goes between the explanation and the field (options); `number`: the number asked for in it, without
/// which the action isn't allowed either.
pub fn typed_confirm(win: &Window, title: &str, body: &str, expected: &str, confirm_label: &str, extra: Option<gtk::Widget>, number: Option<(gtk::Entry, std::ops::RangeInclusive<i64>)>, on: impl Fn() + 'static) -> adw::AlertDialog {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(x) = extra {
        b.append(&x);
    }
    b.append(&gtk::Label::builder().label(t("This can't be undone. Type this to confirm:")).xalign(0.0).wrap(true).css_classes(["caption"]).build());
    b.append(&gtk::Label::builder().label(expected).attributes(&no_hyphens()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["mono", "accent-text"]).build());
    let entry = gtk::Entry::new();
    entry.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE);
    b.append(&entry);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
    d.set_response_enabled("ok", false);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    let allow = {
        let (d, e, exp, number) = (d.clone(), entry.clone(), expected.to_string(), number.clone());
        move || {
            let number_ok = number.as_ref().is_none_or(|(n, range)| mark(n, n.text().trim().parse::<i64>().is_ok_and(|v| range.contains(&v))));
            d.set_response_enabled("ok", typed_matches(&e.text(), &exp) && number_ok);
        }
    };
    if let Some((n, _)) = &number {
        let a = allow.clone();
        n.connect_changed(move |_| a());
    }
    entry.connect_changed(move |_| allow());
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on();
        }
    });
    d.present(Some(win.widget()));
    entry.grab_focus();
    d
}

/// Marks a field that can't be used as it is; gives `ok` back.
pub fn mark(e: &gtk::Entry, ok: bool) -> bool {
    if ok { e.remove_css_class("error") } else { e.add_css_class("error") }
    e.update_state(&[gtk::accessible::State::Invalid(if ok { gtk::AccessibleInvalidState::False } else { gtk::AccessibleInvalidState::True })]);
    ok
}

/// What was typed is exactly the ID asked for (spaces around it from the keyboard aside): no part
/// of it, no other capitals.
fn typed_matches(typed: &str, expected: &str) -> bool {
    !expected.is_empty() && typed.trim() == expected
}

/// A dialog with a form (`content`) and a confirm button that `valid` enables. `on` runs on confirm.
pub fn form_dialog(win: &Window, title: &str, body: Option<&str>, content: &impl IsA<gtk::Widget>, confirm_label: &str, destructive: bool) -> adw::AlertDialog {
    let d = adw::AlertDialog::new(Some(title), body);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_extra_child(Some(content));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    let _ = win;
    d
}

/// A labelled text entry for dialogs.
pub fn field(label: &str, text: &str) -> (gtk::Box, gtk::Entry) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&gtk::Label::builder().label(label).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption", "dim-label"]).build());
    let e = gtk::Entry::builder().text(text).build();
    b.append(&e);
    (b, e)
}

/// A check box with a wrapped label and an optional explanation under it, for dialogs.
pub fn check(label: &str, sub: Option<&str>, active: bool) -> (gtk::Box, gtk::CheckButton) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let c = gtk::CheckButton::builder().active(active).build();
    let l = gtk::Label::builder().label(label).wrap(true).xalign(0.0).build();
    c.set_child(Some(&l));
    b.append(&c);
    if let Some(s) = sub {
        let sl = gtk::Label::builder().label(s).wrap(true).xalign(0.0).css_classes(["caption", "dim-label"]).margin_start(28).build();
        b.append(&sl);
    }
    (b, c)
}

// ---------------------------------------------------------------- paged lists

pub type PageFuture<T> = Pin<Box<dyn Future<Output = Result<(Vec<T>, Option<String>, i64), ApiError>> + Send>>;

/// A list loaded page by page (the Users, Rooms, Reports and media lists): the first page on
/// [Paged::reload], more with "Load more". Shows a spinner, an error with Retry, or an empty state.
pub struct Paged<T: Send + 'static> {
    pub root: gtk::Box,
    head: gtk::Box,
    list: gtk::ListBox,
    status: gtk::Box,
    more: gtk::Button,
    load: Box<dyn Fn(Option<String>) -> PageFuture<T>>,
    row: Box<dyn Fn(&T) -> gtk::ListBoxRow>,
    count: Box<dyn Fn(i64) -> String>,
    empty: Box<dyn Fn() -> gtk::Widget>,
    /// Which first-page load is current: an older answer is dropped.
    generation: Cell<u64>,
    next: RefCell<Option<String>>,
    loading: Cell<bool>,
    has_items: Cell<bool>,
    filter: RefCell<Option<Box<dyn Fn(&T) -> bool>>>,
}

impl<T: Send + 'static> Paged<T> {
    pub fn new(load: impl Fn(Option<String>) -> PageFuture<T> + 'static, row: impl Fn(&T) -> gtk::ListBoxRow + 'static, count: impl Fn(i64) -> String + 'static, empty: impl Fn() -> gtk::Widget + 'static) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let list = flat_list();
        let status = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let more = gtk::Button::builder().label(t("Load more")).css_classes(["flat"]).margin_top(8).margin_bottom(8).halign(gtk::Align::Center).visible(false).build();
        root.append(&head);
        root.append(&list);
        root.append(&status);
        root.append(&more);
        let me = Rc::new(Self {
            root,
            head,
            list,
            status,
            more: more.clone(),
            load: Box::new(load),
            row: Box::new(row),
            count: Box::new(count),
            empty: Box::new(empty),
            generation: Cell::new(0),
            next: RefCell::new(None),
            loading: Cell::new(false),
            has_items: Cell::new(false),
            filter: RefCell::new(None),
        });
        let w = Rc::downgrade(&me);
        more.connect_clicked(move |_| {
            if let Some(m) = w.upgrade() {
                m.load_more();
            }
        });
        me
    }

    /// The button that loads the next page ("Load older" for messages).
    pub fn set_more_label(&self, s: &str) {
        self.more.set_label(s);
    }

    /// Only items `f` accepts are shown (guests, large rooms).
    pub fn set_filter(&self, f: Option<Box<dyn Fn(&T) -> bool>>) {
        self.filter.replace(f);
    }

    fn clear_status(&self) {
        while let Some(c) = self.status.first_child() {
            self.status.remove(&c);
            crate::ui::release::removed(&c);
        }
    }

    pub fn reload(self: &Rc<Self>) {
        let g = self.generation.get() + 1;
        self.generation.set(g);
        self.next.replace(None);
        self.more.set_visible(false);
        if !self.has_items.get() {
            self.clear_status();
            self.status.append(&widgets::loading());
        }
        self.fetch(None, g, true);
    }

    fn load_more(self: &Rc<Self>) {
        if self.loading.get() {
            return;
        }
        let next = self.next.borrow().clone();
        if next.is_some() {
            self.more.set_sensitive(false);
            self.fetch(next, self.generation.get(), false);
        }
    }

    fn fetch(self: &Rc<Self>, from: Option<String>, g: u64, first: bool) {
        self.loading.set(true);
        let fut = (self.load)(from);
        let me = self.clone();
        rt::spawn_local(async move {
            let r = rt::run(fut).await;
            if me.generation.get() != g {
                return;
            }
            me.loading.set(false);
            me.more.set_sensitive(true);
            me.clear_status();
            match r {
                Ok((items, next, total)) => {
                    if first {
                        while let Some(c) = me.list.first_child() {
                            me.list.remove(&c);
                            crate::ui::release::removed(&c);
                        }
                        while let Some(c) = me.head.first_child() {
                            me.head.remove(&c);
                            crate::ui::release::removed(&c);
                        }
                        me.has_items.set(false);
                    }
                    let filter = me.filter.borrow();
                    for it in items.iter().filter(|i| filter.as_ref().is_none_or(|f| f(i))) {
                        me.list.append(&(me.row)(it));
                        me.has_items.set(true);
                    }
                    drop(filter);
                    if me.has_items.get() {
                        if first {
                            me.head.append(&count_line(&(me.count)(total)));
                        }
                    } else if first {
                        me.status.append(&(me.empty)());
                    }
                    me.more.set_visible(next.is_some());
                    me.next.replace(next);
                }
                Err(e) => {
                    let e = anyhow::Error::new(e);
                    session::report_error(&e);
                    let m2 = me.clone();
                    let retry = move || if first { m2.reload() } else { m2.load_more() };
                    if me.has_items.get() && !first {
                        me.status.append(&error_block(&e, retry));
                        me.more.set_visible(me.next.borrow().is_some());
                    } else {
                        if first {
                            while let Some(c) = me.list.first_child() {
                                me.list.remove(&c);
                                crate::ui::release::removed(&c);
                            }
                            while let Some(c) = me.head.first_child() {
                                me.head.remove(&c);
                                crate::ui::release::removed(&c);
                            }
                            me.has_items.set(false);
                        }
                        me.status.append(&error_block(&e, retry));
                    }
                }
            }
        });
    }
}

/// An error in a list, with what went wrong and a Retry (ErrorBlock).
pub fn error_block(e: &anyhow::Error, retry: impl Fn() + 'static) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b.set_margin_top(16);
    b.set_margin_bottom(16);
    b.append(&widgets::text(&crate::ui::util::humanize(e), &["error-text"]));
    let r = gtk::Button::builder().label(t("Retry")).css_classes(["flat"]).halign(gtk::Align::Start).build();
    let retry = Rc::new(retry);
    let again = retry.clone();
    r.connect_clicked(move |_| again());
    b.append(&r);
    // While the connection banner at the top says what's wrong (with its own Retry): not twice. Only the tabs have that
    // banner; a page opened from them stayed empty.
    // Once the banner's Retry worked, the tab loads again by itself (a tab that isn't shown: when it is opened).
    let due = Rc::new(Cell::new(false));
    let d = due.clone();
    b.connect_map(move |_| {
        if d.replace(false) {
            let retry = retry.clone();
            glib::idle_add_local_once(move || retry());
        }
    });
    let show = move |b: &gtk::Box| {
        let banner = b.ancestor(adw::ViewStack::static_type()).is_some() && session::connection().error.is_some_and(|e| !matches!(e, ApiError::Locked));
        due.set(due.get() || banner);
        b.set_visible(!banner);
    };
    let s2 = show.clone();
    b.connect_root_notify(move |b| s2(b));
    let w = b.downgrade();
    session::watch_connection(&b, move || {
        if let Some(b) = w.upgrade() {
            show(&b);
        }
    });
    b
}

/// Space at the end of a tab's list so the last row clears the floating tab bar.
pub fn end_spacer() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_size_request(-1, widgets::BOTTOM_CLEARANCE);
    b
}

/// Runs `f` after the user stops typing for a moment (a search waits for typing to pause).
pub fn debounce(entry: &gtk::SearchEntry, f: impl Fn(String) + 'static) {
    let generation = Rc::new(Cell::new(0u32));
    let f = Rc::new(f);
    entry.connect_search_changed(move |e| {
        let g = generation.get() + 1;
        generation.set(g);
        let (generation, f, text) = (generation.clone(), f.clone(), e.text().to_string());
        glib::timeout_add_local_once(std::time::Duration::from_millis(if text.is_empty() { 0 } else { 350 }), move || {
            if generation.get() == g {
                f(text);
            }
        });
    });
}

/// Pretty JSON for showing an event.
pub fn pretty(v: &serde_json::Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// A strong random password: 20 characters from letters, digits and a few symbols.
pub fn strong_password() -> String {
    use rand::Rng;
    let chars: Vec<char> = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789-_.!@#%".chars().collect();
    let mut r = rand::rngs::OsRng;
    (0..20).map(|_| chars[r.gen_range(0..chars.len())]).collect()
}

#[cfg(test)]
mod tests {

    #[test]
    fn typed_confirmation_is_exact() {
        use super::typed_matches;
        assert!(typed_matches("@anna:example.org", "@anna:example.org"));
        assert!(typed_matches("  !room:example.org \n", "!room:example.org"));
        for wrong in ["", "@anna", "@anna:example.or", "@Anna:example.org", "@anna:example.org x", "anna:example.org"] {
            assert!(!typed_matches(wrong, "@anna:example.org"), "{wrong:?}");
        }
        // Nothing to type means nothing to confirm with.
        assert!(!typed_matches("", ""));
    }
    #[test]
    fn mxc() {
        assert!(super::valid_mxc("example.org", "abcDEF_12-x"));
        assert!(super::valid_mxc("example.org:8448", "abc"));
        assert!(super::valid_mxc("[::1]:8448", "abc"));
        assert!(!super::valid_mxc("..", "abc"));
        assert!(!super::valid_mxc("example.org", "../x"));
        assert!(!super::valid_mxc("exa/mple", "abc"));
    }
}

/// The Pulse hero (PulseRingHero, CtrlHeroRing): one glowing 236 ring, lit for `fraction` with the
/// accent running lighter halfway round, filling up when it appears, with a big value and a label
/// inside and a line under it.
pub fn ring_hero(value: &str, label: &str, fraction: f64, line: Option<&str>) -> gtk::Box {
    const SIZE: i32 = 236;
    const STROKE: f64 = 18.0;
    let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
    root.add_css_class("ring-hero");
    let area = gtk::DrawingArea::builder().content_width(SIZE).content_height(SIZE).halign(gtk::Align::Center).build();
    // The page is built again on every refresh: the ring goes on from where it stood.
    thread_local! {
        static LAST: Cell<f64> = const { Cell::new(0.0) };
    }
    let target = fraction.clamp(0.0, 1.0);
    let from = LAST.with(|l| l.replace(target));
    let shown = Rc::new(Cell::new(from));
    let sh = shown.clone();
    let sg = shown.clone();
    area.set_draw_func(move |_, cr, w, h| {
        let pal = crate::theme::palette();
        let size = w.min(h) as f64;
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let r = size / 2.0 - (STROKE / 2.0 + 8.0);
        let set = |c: crate::theme::Rgb, a: f64| cr.set_source_rgba(c.0 as f64, c.1 as f64, c.2 as f64, a);
        set(pal.ring_track, 1.0);
        cr.set_line_width(STROKE);
        cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
        let sweep = sh.get() * std::f64::consts::TAU;
        if sweep <= 0.0 {
            return;
        }
        let start = -std::f64::consts::FRAC_PI_2;
        let light = pal.accent.lerp(crate::theme::Rgb(1.0, 1.0, 1.0), 0.45);
        // Drawn in short pieces so the colour runs along the ring: accent, lighter halfway round, accent.
        cr.set_line_width(STROKE);
        let n = ((sweep / std::f64::consts::TAU) * 120.0).ceil().max(1.0) as usize;
        for i in 0..n {
            let a0 = start + sweep * i as f64 / n as f64;
            let a1 = start + sweep * (i + 1) as f64 / n as f64;
            let pos = ((a0 + a1) / 2.0 - start) / std::f64::consts::TAU;
            let f = 1.0 - (pos * 2.0 - 1.0).abs();
            set(pal.accent.lerp(light, f as f32), 1.0);
            cr.set_line_cap(if i > 0 && i + 1 < n { gtk::cairo::LineCap::Butt } else { gtk::cairo::LineCap::Round });
            cr.arc(cx, cy, r, a0, a1 + 0.002);
            let _ = cr.stroke();
        }
    });
    // Fills up like the Android ring (900 ms) the first time. After that a small step is drawn at once and
    // a bigger one in six pictures: a frame for every step of every update kept the screen drawing.
    if (target - from).abs() > 0.0005 {
        let a = area.downgrade();
        // One step; false when it is over (done, or this ring was built again meanwhile).
        let go = move |p: f64| {
            let Some(a) = a.upgrade() else { return false };
            shown.set(from + (target - from) * (1.0 - (1.0 - p).powi(3)));
            a.queue_draw();
            p < 1.0
        };
        if from <= 0.0 {
            let begin = std::time::Instant::now();
            area.add_tick_callback(move |_, _| if go((begin.elapsed().as_secs_f64() / 0.9).min(1.0)) { glib::ControlFlow::Continue } else { glib::ControlFlow::Break });
        } else if (target - from).abs() < 0.08 {
            go(1.0);
        } else {
            let step = std::cell::Cell::new(0u32);
            glib::timeout_add_local(std::time::Duration::from_millis(70), move || {
                step.set(step.get() + 1);
                if go(step.get() as f64 / 6.0) { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
            });
        }
    }
    let a2 = area.downgrade();
    crate::theme::on_change(move || match a2.upgrade() {
        Some(a) => {
            a.queue_draw();
            true
        }
        None => false,
    });
    let over = gtk::Overlay::new();
    // The glow (CtrlHeroRing): the lit arc at 55% (35% in light mode) under the ring, blurred 14 like
    // Compose's blur(14.dp) (glow.rs).
    let glow = crate::ui::glow::Glow::new(&crate::ui::flat::Flat::new(&area), 14.0, move |cr, w, h| {
        let sweep = sg.get() * std::f64::consts::TAU;
        if sweep <= 0.0 {
            return;
        }
        let pal = crate::theme::palette();
        let c = pal.accent;
        let stroke = STROKE as f64;
        let r = w.min(h) as f64 / 2.0 - (stroke / 2.0 + 8.0);
        let start = -std::f64::consts::FRAC_PI_2;
        cr.set_source_rgba(c.0 as f64, c.1 as f64, c.2 as f64, if pal.dark { 0.55 } else { 0.35 });
        cr.set_line_width(stroke);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.arc(w as f64 / 2.0, h as f64 / 2.0, r, start, start + sweep);
        let _ = cr.stroke();
    });
    over.set_child(Some(&glow));
    over.set_halign(gtk::Align::Center);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
    inner.set_valign(gtk::Align::Center);
    inner.set_halign(gtk::Align::Center);
    let v = gtk::Label::builder().label(value).css_classes(["hero-ring-value"]).max_width_chars(6).ellipsize(gtk::pango::EllipsizeMode::End).build();
    // Long numbers get smaller to fit inside the ring (TextAutoSize, 56 down to 26).
    let n = value.chars().count();
    if n > 5 {
        v.add_css_class(if n > 8 { "smallest" } else { "smaller" });
    }
    inner.append(&v);
    let word = gtk::Label::builder().label(label).css_classes(["hero-ring-label"]).build();
    inner.append(&word);
    // The ring doesn't grow with the text: above 1.3 times, what stands inside would lie on it.
    let scale = v.settings().gtk_xft_dpi() as f64 / (96.0 * 1024.0);
    if scale > 1.3 {
        for l in [&v, &word] {
            let small = gtk::pango::AttrList::new();
            small.insert(gtk::pango::AttrFloat::new_scale(1.3 / scale));
            l.set_attributes(Some(&small));
        }
    }
    over.add_overlay(&inner);
    root.append(&over);
    if let Some(l) = line {
        root.append(&gtk::Label::builder().label(l).wrap(true).justify(gtk::Justification::Center).css_classes(["hero-line"]).build());
    }
    root
}
