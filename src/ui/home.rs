// SPDX-License-Identifier: GPL-3.0-only
//! Overview, Users, Rooms, Media and Reports on the floating tab bar; the profile picture at the top
//! right opens You (AppRoot.kt, Ctrl.kt ProfileButton).

use adw::prelude::*;

use crate::data::session;
use crate::i18n::t;
use crate::ui::window::Window;

/// The profile picture, top right on every main screen: the active server's first letter.
pub fn avatar(win: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().tooltip_text(t("You")).css_classes(["profile-button"]).valign(gtk::Align::Center).build();
    let fill = {
        let b = b.clone();
        move || match session::active().and_then(|s| s.initial()) {
            Some(i) => {
                b.set_icon_name("");
                b.set_label(&i);
            }
            None => b.set_icon_name(if session::active().is_some() { "avatar-default-symbolic" } else { "network-server-symbolic" }),
        }
    };
    fill();
    session::watch_active(&b, fill);
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::you::open(&w));
    b.upcast()
}

/// The header of a main tab: the wordmark on the left, the profile picture on the right.
pub fn tab_header(win: &Window) -> adw::HeaderBar {
    let h = adw::HeaderBar::new();
    h.set_show_title(false);
    h.set_show_end_title_buttons(false);
    h.set_show_start_title_buttons(false);
    h.pack_start(&gtk::Label::builder().label("SynapseCtrl").css_classes(["ctrl-wordmark"]).build());
    h.pack_end(&avatar(win));
    h
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    let tabs: [(&str, &str, &str); 5] = [
        ("overview", t("Overview"), "view-grid-symbolic"),
        ("users", t("Users"), "system-users-symbolic"),
        ("rooms", t("Rooms"), "chat-message-new-symbolic"),
        ("media", t("Media"), "folder-pictures-symbolic"),
        ("reports", t("Reports"), "mail-mark-important-symbolic"),
    ];
    let mut headers = vec![];
    for (name, title, icon) in tabs {
        let h = tab_header(win);
        let content = match name {
            "overview" => crate::ui::overview::tab(win),
            "users" => crate::ui::users::tab(win),
            "rooms" => crate::ui::rooms::tab(win),
            "media" => crate::ui::media::tab(win),
            _ => crate::ui::reports::tab(win),
        };
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&h);
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(h);
    }
    let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Narrow).build();
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    bar.append(&switcher);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    overlay.add_overlay(&bar);
    // Tablets and landscape: the tabs move to the header, the floating bar goes.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar, "visible", Some(&false.to_value()));
    for h in &headers {
        let top = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).visible(false).build();
        h.set_title_widget(Some(&top));
        h.set_show_title(true);
        wide.add_setter(&top, "visible", Some(&true.to_value()));
    }
    win.widget().add_breakpoint(wide);
    win.set_tabs(Some(stack.clone()));
    // For checking screens on a device: SYNAPSECTRL_TAB=users, SYNAPSECTRL_PAGE=you|settings|user/@a:b|…
    if let Ok(t) = std::env::var("SYNAPSECTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    if let Ok(p) = std::env::var("SYNAPSECTRL_PAGE") {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || crate::ui::open_target(&w, &p));
    }
    adw::NavigationPage::builder().title("SynapseCtrl").tag("home").child(&overlay).build()
}
