// SPDX-License-Identifier: GPL-3.0-only
//! Ctrl building blocks shared by every screen (Ui.kt, Signal.kt): pages with a header, groups of
//! rows with a label and footer, switches, choices, confirmations, empty and error states, chips and
//! progress bars.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;
use crate::rt;
use crate::ui::window::Window;

/// Space under a tab's content for the floating tab bar.
pub const BOTTOM_CLEARANCE: i32 = 92;

// ---------------------------------------------------------------- pages

/// A pushed screen with its top bar (ScreenTopBar): a 44 round back button with a thin edge, then the
/// title on the left in the system font (20, semibold); actions go on the right (`pack_end` on the
/// returned header). `content` goes below (put it in [scroll] yourself when it should scroll).
pub fn page(title: &str, content: &impl IsA<gtk::Widget>) -> (adw::NavigationPage, adw::HeaderBar) {
    let header = back_bar(title);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(content));
    (adw::NavigationPage::builder().title(if title.is_empty() { "SynapseCtrl" } else { title }).child(&tv).build(), header)
}

/// The top bar of a pushed screen (ScreenTopBar): the round back button and the title on the left.
pub fn back_bar(title: &str) -> adw::HeaderBar {
    let hb = adw::HeaderBar::builder().show_back_button(false).show_start_title_buttons(false).show_end_title_buttons(false).css_classes(["ctrl-backbar"]).build();
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(t("Back")).css_classes(["square-button"]).valign(gtk::Align::Center).action_name("navigation.pop").build();
    hb.pack_start(&back);
    let tl = gtk::Label::builder().label(title).xalign(0.0).max_width_chars(26 * 98304 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304)).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["back-title"]).valign(gtk::Align::Center).build();
    hb.pack_start(&tl);
    fit_title(&hb, &tl);
    hb
}

/// A title that needs more than two lines beside the bar's buttons gets a little smaller, and else ends in "…":
/// the bar gives it the width two lines need, even when that runs off the screen.
fn fit_title(hb: &adw::HeaderBar, tl: &gtk::Label) {
    let fit = {
        let (hb, tl) = (hb.downgrade(), tl.downgrade());
        move || {
            let (Some(hb), Some(tl)) = (hb.upgrade(), tl.upgrade()) else { return };
            let least = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).0;
            let Some(window) = hb.root().map(|r| r.width()).filter(|w| *w > 0) else { return };
            // (Everything in the bar but the title has a fixed width.)
            let room = window - (least(hb.upcast_ref()) - least(tl.upcast_ref())) - 2;
            let smaller = |scale: f64| {
                let a = gtk::pango::AttrList::new();
                if scale < 1.0 {
                    a.insert(gtk::pango::AttrFloat::new_scale(scale));
                }
                a
            };
            let two_lines = |scale: f64, mode: gtk::pango::WrapMode| {
                let l = tl.create_pango_layout(Some(tl.text().as_str()));
                l.set_attributes(Some(&smaller(scale)));
                l.set_wrap(mode);
                l.set_width(room * gtk::pango::SCALE);
                l.line_count() <= 2 && l.pixel_size().0 <= room
            };
            // (With its words whole if that's possible.)
            let sizes = [1.0, 0.9, 0.8, 0.72];
            let fits = [gtk::pango::WrapMode::Word, gtk::pango::WrapMode::WordChar].into_iter().find_map(|mode| sizes.into_iter().find(|s| two_lines(*s, mode)));
            tl.set_attributes(Some(&smaller(fits.unwrap_or(1.0))));
            tl.set_wrap(fits.is_some());
        }
    };
    let fit = std::rc::Rc::new(fit);
    let f = fit.clone();
    tl.connect_label_notify(move |_| f());
    // (Once the bar has its size: buttons may be added to it after it was made. A turned phone gives it a new one, which
    // the window has a frame after its surface.)
    let soon = std::rc::Rc::new(move |hb: &adw::HeaderBar, turned: bool| {
        let (f, wait) = (fit.clone(), std::cell::Cell::new(turned));
        hb.add_tick_callback(move |hb, _| {
            if wait.replace(false) || hb.width() == 0 {
                return glib::ControlFlow::Continue;
            }
            f();
            glib::ControlFlow::Break
        });
    });
    let watched = std::rc::Rc::new(std::cell::RefCell::new(None));
    let w = watched.clone();
    hb.connect_map(move |hb| {
        soon(hb, false);
        let (Some(surface), s, weak) = (hb.native().and_then(|n| n.surface()), soon.clone(), hb.downgrade()) else { return };
        let id = surface.connect_width_notify(move |_| {
            if let Some(hb) = weak.upgrade() {
                s(&hb, true);
            }
        });
        w.replace(Some((surface, id)));
    });
    hb.connect_unmap(move |_| {
        if let Some((surface, id)) = watched.take() {
            surface.disconnect(id);
        }
    });
}

/// A vertical box in a scrolled, width-clamped column (the usual screen body).
pub fn scroll(body: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(720).tightening_threshold(560).child(body).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build()
}

/// Empties `holder`, whose page is about to be drawn again. The cursor doesn't move to the next thing that takes it: that
/// was the first line of the new page, and the page jumped back to its top after every change.
pub fn take_out(holder: &gtk::Box) {
    if let Some(root) = holder.root() {
        if root.focus().is_some_and(|f| f.is_ancestor(holder)) {
            root.set_focus(None::<&gtk::Widget>);
        }
    }
    while let Some(c) = holder.first_child() {
        holder.remove(&c);
        crate::ui::release::removed(&c);
    }
}

/// A vertical box for a screen body, with the usual bottom padding.
pub fn column() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_margin_bottom(24);
    b
}

/// Big tab title ("Movies").
pub fn tab_title(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).css_classes(["tab-title"]).build()
}

/// A section label (CtrlLabel): the system font, 11, medium, in the muted tone (no capitals since Pulse).
pub fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).css_classes(["ctrl-label"]).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

// ---------------------------------------------------------------- groups and rows

/// A group of rows: optional label above, a rounded list, optional footer below.
#[derive(Clone)]
pub struct Group {
    pub root: gtk::Box,
    pub list: gtk::ListBox,
    footer: gtk::Label,
}

impl Group {
    pub fn new(title: Option<&str>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let title_l = label(title.unwrap_or(""));
        title_l.add_css_class("group-title");
        // (It has the whole width: a long one goes on in a second line in large text.)
        title_l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        title_l.set_wrap(true);
        title_l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        title_l.set_visible(title.is_some());
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        list.add_css_class("group-body");
        let footer = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["group-footer"]).visible(false).build();
        root.append(&title_l);
        root.append(&list);
        root.append(&footer);
        root.set_margin_top(if title.is_some() { 0 } else { 14 });
        Self { root, list, footer }
    }
    pub fn with_footer(self, text: &str) -> Self {
        self.set_footer(Some(text));
        self
    }
    pub fn set_footer(&self, text: Option<&str>) {
        self.footer.set_label(text.unwrap_or(""));
        self.footer.set_visible(text.is_some_and(|t| !t.is_empty()));
    }
    /// Adds a row (any widget).
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        self.list.append(w);
    }
    /// Hides the whole group (label, list and footer).
    pub fn set_visible(&self, v: bool) {
        self.root.set_visible(v);
    }
}

/// A row's icon in its small rounded tile (GroupRow: 36, corners 12, the raised tone, icon 18 in the text colour).
pub fn row_tile(name: &str) -> gtk::Image {
    let i = gtk::Image::from_icon_name(name);
    i.add_css_class("row-tile");
    i.set_valign(gtk::Align::Center);
    i
}

fn prefix_icon(row: &adw::ActionRow, icon: Option<&str>) {
    if let Some(i) = icon {
        row.add_prefix(&row_tile(i));
    }
}

/// A row with a title and optional subtitle and icon. Not tappable.
pub fn row(title: &str, subtitle: Option<&str>, icon: Option<&str>) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(glib::markup_escape_text(title)).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    r.set_subtitle_lines(8);
    prefix_icon(&r, icon);
    r
}

/// A tappable row with a chevron.
pub fn nav_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A tappable row without a chevron.
pub fn button_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A switch row; `on` gets the new value when you flip it.
pub fn switch_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, active: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(glib::markup_escape_text(title)).active(active).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    if let Some(i) = icon {
        r.add_prefix(&row_tile(i));
    }
    r.connect_active_notify(move |r| {
        // A light tick when flipped, like the system switches (islandToggle).
        crate::ui::util::haptic(if r.is_active() { crate::haptic::ON } else { crate::haptic::OFF });
        on(r.is_active())
    });
    r
}

/// A switch that shows how it is on the server and only asks: `on` gets what you want, and the switch stays as it
/// is until the page is loaded again. (Setting it back starts the same notification over, it isn't nested: only the
/// value tells the two apart. A flag around set_active is down again by then, and it never ended.)
pub fn asking_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, active: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(glib::markup_escape_text(title)).active(active).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    if let Some(i) = icon {
        r.add_prefix(&row_tile(i));
    }
    r.connect_active_notify(move |r| {
        if r.is_active() == active {
            return;
        }
        r.set_active(active);
        crate::ui::util::haptic(if active { crate::haptic::OFF } else { crate::haptic::ON });
        on(!active)
    });
    r
}

/// A row showing the current choice; tapping it opens [choose].
pub fn choice_row<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon: Option<&str>, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, l)| l.clone()).unwrap_or_default();
    let r = row(title, Some(&current), icon);
    r.add_suffix(&gtk::Image::from_icon_name("pan-down-symbolic"));
    r.set_activatable(true);
    let state = Rc::new(RefCell::new(selected));
    let on = Rc::new(on);
    let (w, t2) = (win.clone(), title.to_string());
    r.connect_activated(move |row| {
        let (row, state, on, options) = (row.clone(), state.clone(), on.clone(), options.clone());
        let sel = state.borrow().clone();
        choose(&w, &t2, None, options.clone(), Some(sel), move |v| {
            row.set_subtitle(&glib::markup_escape_text(&options.iter().find(|(x, _)| *x == v).map(|(_, l)| l.clone()).unwrap_or_default()));
            state.replace(v.clone());
            on(v);
        });
    });
    r
}

/// A text entry row.
pub fn entry_row(title: &str, text: &str) -> adw::EntryRow {
    let e = adw::EntryRow::builder().title(title).text(text).build();
    crate::ui::hint::fits(&e);
    e
}

// ---------------------------------------------------------------- dialogs

/// A bottom sheet / dialog listing `options`; the chosen one goes to `on` (ChoiceSheet).
pub fn choose<T: Clone + PartialEq + 'static>(win: &Window, title: &str, body: Option<&str>, options: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) {
    let d = adw::Dialog::builder().title(title).content_width(420).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let on = Rc::new(on);
    let mut group: Option<gtk::CheckButton> = None;
    for (v, l) in options {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&l)).activatable(true).build();
        // Without a current choice it's a list of actions: no radio buttons.
        if selected.is_some() {
            let check = gtk::CheckButton::new();
            if let Some(g) = &group {
                check.set_group(Some(g));
            } else {
                group = Some(check.clone());
            }
            check.set_active(selected.as_ref() == Some(&v));
            check.set_can_target(false);
            r.add_prefix(&check);
        }
        let (d, on) = (d.clone(), on.clone());
        r.connect_activated(move |_| {
            d.close();
            on(v.clone());
        });
        list.append(&r);
    }
    let body_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body_box.set_margin_start(12);
    body_box.set_margin_end(12);
    body_box.set_margin_bottom(18);
    if let Some(b) = body {
        body_box.append(&gtk::Label::builder().label(b).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).xalign(0.0).css_classes(["dim-label"]).build());
    }
    body_box.append(&list);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(560).child(&body_box).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

/// The buttons of a question show their whole text, on two lines when it's long in large text.
pub fn whole_buttons(w: &gtk::Widget) {
    // (A row of chips scrolls sideways: a chip keeps its one line.)
    if w.has_css_class("filter-chips") {
        return;
    }
    if let Some(l) = w.downcast_ref::<gtk::Button>().and_then(|b| b.child()).and_downcast::<gtk::Label>() {
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
        // (The dialog counts with one line: the room for a second one is asked for when its width is known.)
        l.add_tick_callback(|l, _| {
            if l.width() == 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            l.set_height_request(-1); // (what was asked for a longer text)
            l.set_height_request(l.measure(gtk::Orientation::Vertical, l.width()).1);
            gtk::glib::ControlFlow::Break
        });
        return;
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        whole_buttons(&ch);
        c = ch.next_sibling();
    }
}

/// Asks before doing something. `destructive` paints the confirm button red.
pub fn confirm(win: &Window, title: &str, body: Option<&str>, confirm_label: &str, destructive: bool, on: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), body);
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on();
        }
    });
    d.present(Some(win.widget()));
}

/// A message with an OK button.
pub fn message(win: &Window, title: &str, body: &str) {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.add_response("ok", t("OK"));
    d.present(Some(win.widget()));
}

// ---------------------------------------------------------------- states

/// A centred message with an icon and optional button (MessageView).
pub fn empty(icon: &str, title: &str, body: Option<&str>) -> adw::StatusPage {
    let s = adw::StatusPage::builder().icon_name(icon).title(title).build();
    if let Some(b) = body {
        s.set_description(Some(&glib::markup_escape_text(b)));
    }
    s.add_css_class("compact");
    crate::ui::fold::whole(&s);
    s
}

pub fn empty_with_button(icon: &str, title: &str, body: Option<&str>, button: &str, on: impl Fn() + 'static) -> adw::StatusPage {
    let s = empty(icon, title, body);
    let b = gtk::Button::builder().label(button).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    b.connect_clicked(move |_| on());
    s.set_child(Some(&b));
    s
}

/// "Loading": an arc that turns ten times a second, and only while it is on screen in a window
/// that isn't covered. (AdwSpinner draws at the display's rate, 120 pictures a second of the whole
/// window: on a server that is slow to answer that was most of the cost of a cold start.)
pub fn loading() -> gtk::Widget {
    use std::cell::{Cell, RefCell};
    let s = gtk::DrawingArea::new();
    s.set_accessible_role(gtk::AccessibleRole::ProgressBar);
    s.update_property(&[gtk::accessible::Property::Label(t("Loading…"))]);
    let step = Rc::new(Cell::new(0u32));
    {
        let step = step.clone();
        s.set_draw_func(move |a, cr, w, h| {
            let c = a.color();
            let (cx, cy, r) = (w as f64 / 2.0, h as f64 / 2.0, (w.min(h) as f64 / 2.0 - 3.0).max(1.0));
            cr.set_line_width(4.0);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, 0.18);
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            let a0 = step.get() as f64 * std::f64::consts::TAU / 10.0;
            cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
            cr.arc(cx, cy, r, a0, a0 + std::f64::consts::TAU * 0.28);
            let _ = cr.stroke();
        });
    }
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    {
        let (timer, step) = (timer.clone(), step.clone());
        s.connect_map(move |a| {
            let (weak, step) = (a.downgrade(), step.clone());
            let id = glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                let Some(a) = weak.upgrade() else { return glib::ControlFlow::Break };
                // Covered by another app or the lock screen: nothing to turn.
                let covered = a.root().and_then(|r| r.downcast::<gtk::Window>().ok()).is_some_and(|w| w.is_suspended());
                if !covered {
                    step.set((step.get() + 1) % 10);
                    a.queue_draw();
                }
                glib::ControlFlow::Continue
            });
            if let Some(old) = timer.borrow_mut().replace(id) {
                old.remove();
            }
        });
    }
    {
        let timer = timer.clone();
        s.connect_unmap(move |_| {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
        });
    }
    s.add_css_class("accent-text");
    s.set_size_request(40, 40);
    s.set_halign(gtk::Align::Center);
    s.set_valign(gtk::Align::Center);
    s.set_vexpand(true);
    s.set_margin_top(40);
    s.set_margin_bottom(40);
    s.upcast()
}

/// "Couldn't load this" with the reason and a Retry button.
pub fn error_view(err: &anyhow::Error, retry: impl Fn() + 'static) -> adw::StatusPage {
    empty_with_button("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(err)), t("Retry"), retry)
}

/// A screen area that is loading, failed, or shows content. `load` runs on Tokio; `show` builds the
/// content on the main loop. Call [Loader::reload] again to refresh.
pub struct Loader<T: Send + 'static> {
    pub stack: gtk::Stack,
    load: Rc<dyn Fn() -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send>>>,
    show: Rc<dyn Fn(T) -> gtk::Widget>,
    quiet: std::cell::Cell<bool>,
}

impl<T: Send + 'static> Loader<T> {
    pub fn new<F, Fut, S>(load: F, show: S) -> Rc<Self>
    where
        F: Fn() -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
        S: Fn(T) -> gtk::Widget + 'static,
    {
        let stack = gtk::Stack::builder().vexpand(true).transition_type(gtk::StackTransitionType::Crossfade).build();
        stack.add_named(&loading(), Some("loading"));
        let me = Rc::new(Self { stack, load: Rc::new(move || Box::pin(load())), show: Rc::new(show), quiet: std::cell::Cell::new(false) });
        me.reload();
        me
    }

    /// Loads again; keeps the current content on screen while it loads (no spinner) once shown.
    pub fn reload(self: &Rc<Self>) {
        let fut = (self.load)();
        let me = self.clone();
        if self.stack.child_by_name("content").is_none() || !self.quiet.get() {
            if self.stack.child_by_name("content").is_none() {
                self.stack.set_visible_child_name("loading");
            }
        }
        rt::spawn_local(async move {
            let r = rt::run(fut).await;
            me.quiet.set(true);
            match r {
                Ok(v) => {
                    let w = (me.show)(v);
                    if let Some(old) = me.stack.child_by_name("content") {
                        me.stack.remove(&old);
                        // Never shown again: its handlers (often holding this loader) go (release.rs).
                        crate::ui::release::removed(&old);
                    }
                    me.stack.add_named(&w, Some("content"));
                    me.stack.set_visible_child_name("content");
                }
                Err(e) => {
                    crate::data::session::report_error(&e);
                    if let Some(old) = me.stack.child_by_name("error") {
                        me.stack.remove(&old);
                        // Never shown again: its handlers (often holding this loader) go (release.rs).
                        crate::ui::release::removed(&old);
                    }
                    let m2 = me.clone();
                    let v = error_view(&e, move || m2.reload());
                    me.stack.add_named(&v, Some("error"));
                    me.stack.set_visible_child_name("error");
                }
            }
        });
    }
}

// ---------------------------------------------------------------- small pieces

/// A wrapped body text label.
pub fn text(s: &str, css: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(s).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).build();
    for c in css {
        l.add_css_class(c);
    }
    l
}

/// The main call to action (CtrlButton): the strong accent tone, fully round, 56 tall.
pub fn cta(label: &str, icon: Option<&str>, on: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["cta"]).build();
    let content = adw::ButtonContent::builder().label(label).build();
    match icon {
        Some(i) => content.set_icon_name(i),
        // Without an icon AdwButtonContent still keeps room for one, and the label sat off-centre.
        None => {
            // The icon sits inside the content's own box.
            let mut w = content.first_child();
            while let Some(c) = w {
                if c.is::<gtk::Image>() {
                    c.set_visible(false);
                    break;
                }
                w = c.first_child();
            }
        }
    }
    b.set_child(Some(&content));
    crate::ui::fit::button(&b);
    b.connect_clicked(on);
    b
}

/// A header button with an icon and a tooltip.
pub fn icon_button(icon: &str, tooltip: &str, on: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["flat"]).build();
    b.connect_clicked(on);
    b
}

/// The chosen chip is always in view, also one past the edge (large text, a page opened on it).
fn keep_chosen_in_view(sc: &gtk::ScrolledWindow, chips: &gtk::Box) {
    let show = {
        let (sc, chips) = (sc.downgrade(), chips.downgrade());
        Rc::new(move || {
            let (Some(sc), Some(chips)) = (sc.upgrade(), chips.upgrade()) else { return };
            let mut c = chips.first_child();
            while let Some(w) = c {
                if w.downcast_ref::<gtk::ToggleButton>().is_some_and(|b| b.is_active()) {
                    if let Some(r) = w.compute_bounds(&chips) {
                        let room = (chips.margin_start() + chips.margin_end()) as f32;
                        sc.hadjustment().clamp_page(r.x() as f64, (r.x() + r.width() + room) as f64);
                    }
                    return;
                }
                c = w.next_sibling();
            }
        })
    };
    // (Laid out for the first time, or for another width.)
    let s2 = show.clone();
    sc.hadjustment().connect_changed(move |_| {
        let s = s2.clone();
        glib::idle_add_local_once(move || s());
    });
    let mut c = chips.first_child();
    while let Some(w) = c {
        if let Some(b) = w.downcast_ref::<gtk::ToggleButton>() {
            let s = show.clone();
            b.connect_toggled(move |b| {
                if b.is_active() {
                    s();
                }
            });
        }
        c = w.next_sibling();
    }
}

/// A row of toggle chips, one per item, exactly one checked (server chips, filter chips).
pub fn chips<T: Clone + PartialEq + 'static>(items: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    b.add_css_class("filter-chips");
    b.set_margin_start(14);
    b.set_margin_end(14);
    b.set_margin_top(4);
    b.set_margin_bottom(6);
    let on = Rc::new(on);
    let mut first: Option<gtk::ToggleButton> = None;
    for (v, l) in items {
        let tb = gtk::ToggleButton::builder().label(l).build();
        if let Some(f) = &first {
            tb.set_group(Some(f));
        } else {
            first = Some(tb.clone());
        }
        tb.set_active(selected.as_ref() == Some(&v));
        let on = on.clone();
        tb.connect_toggled(move |tb| {
            if tb.is_active() {
                on(v.clone());
            }
        });
        b.append(&tb);
    }
    let sc = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&b).build();
    keep_chosen_in_view(&sc, &b);
    sc
}

/// Copies `text` to the clipboard and says so.
pub fn copy(win: &Window, text: &str) {
    win.widget().clipboard().set_text(text);
    win.toast(t("Copied"));
}

thread_local! {
    static SECRET: std::cell::RefCell<Option<(gtk::gdk::ContentProvider, glib::SourceId)>> = const { std::cell::RefCell::new(None) };
}

/// Copies a password, token or push address: marked as secret for clipboard histories (the
/// password-manager hint) and taken off the clipboard again after a minute, if it is still what
/// SynapseCtrl put there.
pub fn copy_secret(win: &Window, text: &str) {
    use gtk::gdk;
    let cb = win.widget().clipboard();
    let plain = gdk::ContentProvider::for_value(&text.to_value());
    let hint = gdk::ContentProvider::for_bytes("x-kde-passwordManagerHint", &glib::Bytes::from_static(b"secret"));
    let provider = gdk::ContentProvider::new_union(&[plain, hint]);
    if cb.set_content(Some(&provider)).is_err() {
        cb.set_text(text);
    }
    let cb2 = cb.clone();
    let id = glib::timeout_add_seconds_local_once(60, move || {
        if let Some((ours, _)) = SECRET.with(|s| s.borrow_mut().take()) {
            if cb2.is_local() && cb2.content().as_ref() == Some(&ours) {
                let _ = cb2.set_content(None::<&gdk::ContentProvider>);
            }
        }
    });
    if let Some((_, old)) = SECRET.with(|s| s.replace(Some((provider, id)))) {
        old.remove();
    }
    win.toast(t("Copied. It leaves the clipboard after a minute."));
}

/// Opens a web link in the browser.
pub fn open_url(win: &Window, url: &str) {
    crate::ui::lock::expect_return();
    let launcher = gtk::UriLauncher::new(url);
    launcher.launch(Some(win.widget()), gtk::gio::Cancellable::NONE, |_| {});
}

/// A text view without a scroller of its own only knows its own lines: while you type past the edge, its page stays where it
/// is and you no longer see what you write. So after each change you make, the page follows the line with the cursor, if that
/// is out of sight or under the floating tab bar.
pub fn follows_cursor(view: &gtk::TextView) {
    use gtk::prelude::*;
    let (view, asked) = (view.downgrade(), std::rc::Rc::new(std::cell::Cell::new(false)));
    let Some(buffer) = view.upgrade().map(|v| v.buffer()) else { return };
    // (Typing, Enter, deleting and pasting; not a text the app puts in.)
    buffer.connect_end_user_action(move |_| {
        let Some(v) = view.upgrade().filter(|v| v.has_focus() && !asked.replace(true)) else { return };
        // The text, and with it the page, gets its new height in the frames after this.
        let (asked, height, frames) = (asked.clone(), std::cell::Cell::new(-1.0), std::cell::Cell::new(0));
        v.add_tick_callback(move |v, _| {
            frames.set(frames.get() + 1);
            let page = v.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
            let upper = page.as_ref().map_or(0.0, |p| p.vadjustment().upper());
            if frames.get() < 3 || (height.replace(upper) != upper && frames.get() < 12) {
                return gtk::glib::ControlFlow::Continue;
            }
            asked.set(false);
            if let Some(page) = page {
                line_in_sight(v, &page);
            }
            gtk::glib::ControlFlow::Break
        });
    });
}

fn line_in_sight(v: &gtk::TextView, page: &gtk::ScrolledWindow) {
    use gtk::prelude::*;
    let line = v.cursor_locations(None).0;
    let (x, y) = v.buffer_to_window_coords(gtk::TextWindowType::Widget, line.x(), line.y());
    let at = |w: &gtk::Widget, x: i32, y: i32| v.compute_point(w, &gtk::graphene::Point::new(x as f32, y as f32));
    let Some(top) = at(page.upcast_ref(), x, y).map(|p| f64::from(p.y())) else { return };
    let (a, bottom) = (page.vadjustment(), top + f64::from(line.height()));
    let room = a.page_size();
    // The tab bar lies over the middle of the end of the page.
    let covered = || {
        let root = v.root()?.upcast::<gtk::Widget>();
        let p = at(&root, v.width() / 2, y + line.height() / 2)?;
        let on = root.pick(f64::from(p.x()), f64::from(p.y()), gtk::PickFlags::INSENSITIVE)?;
        Some(on != *v.upcast_ref::<gtk::Widget>() && !on.is_ancestor(v) && !v.is_ancestor(&on))
    };
    let by = if top < 0.0 {
        top - 8.0
    } else if bottom > room {
        bottom + 8.0 - room
    } else if top > room / 2.0 && covered().unwrap_or(false) {
        (bottom + 96.0 - room).clamp(0.0, top)
    } else {
        return;
    };
    a.set_value(a.value() + by);
}

/// Smaller letters when the widest word of `l` is wider than `room`.
pub fn word_fits(l: &gtk::Label, room: i32) {
    l.set_attributes(None);
    l.set_wrap_mode(gtk::pango::WrapMode::Word);
    let mut scale = 1.0;
    for _ in 0..3 {
        let word = l.measure(gtk::Orientation::Horizontal, -1).0;
        if word <= room || room <= 0 {
            break;
        }
        scale = f64::max(scale * room as f64 / word as f64 * 0.98, 0.65);
        let small = gtk::pango::AttrList::new();
        small.insert(gtk::pango::AttrFloat::new_scale(scale));
        l.set_attributes(Some(&small));
    }
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
}
