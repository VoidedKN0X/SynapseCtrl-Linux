// SPDX-License-Identifier: GPL-3.0-only
//! You (YouScreen.kt): the server you're connected to, servers and read-only mode, Settings, and
//! About with the support links. Opened from the profile picture on any tab.

use adw::prelude::*;

use crate::data::{servers, session};
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/SynapseCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/SynapseCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

pub fn open(win: &Window) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let fill = {
        let (holder, win) = (holder.clone(), win.clone());
        move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            holder.append(&content(&win));
        }
    };
    fill();
    let f2 = fill.clone();
    session::watch_connection(&holder, move || f2());
    let f3 = fill.clone();
    servers::watch(&holder, move || f3());
    let (page, _) = widgets::page(t("You"), &widgets::scroll(&holder));
    win.push(&page);
}

fn content(win: &Window) -> gtk::Box {
    let body = widgets::column();
    let server = session::active();
    let conn = session::connection();

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.set_margin_start(20);
    head.set_margin_end(20);
    head.set_margin_top(8);
    head.set_margin_bottom(16);
    let tile = gtk::Box::builder().css_classes(["avatar-hero"]).width_request(68).height_request(68).valign(gtk::Align::Center).build();
    tile.set_halign(gtk::Align::Start);
    // (Its letter asks for the room inside the tile; the name stands beside it.)
    tile.set_hexpand(false);
    match server.as_ref().and_then(|s| s.initial()) {
        Some(i) => tile.append(&gtk::Label::builder().label(i).hexpand(true).css_classes(["avatar-initial"]).build()),
        None => tile.append(&gtk::Image::builder().icon_name(if server.is_some() { "avatar-default-symbolic" } else { "network-server-symbolic" }).pixel_size(30).hexpand(true).build()),
    }
    head.append(&tile);
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 4);
    texts.set_hexpand(true);
    texts.set_valign(gtk::Align::Center);
    let name = gtk::Label::builder().label(server.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| t("Not connected").into())).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["you-name"]).build();
    // (Beside the tile a name of one word gets smaller letters in large text: "example.org" broke in two.)
    crate::ui::fit::when_sized(&name, |l, width| widgets::word_fits(l, width - 20 - 68 - 16 - 20));
    texts.append(&name);
    match &server {
        Some(s) => {
            texts.append(&gtk::Label::builder().label(s.display_url()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label"]).build());
            let v = conn.status.as_ref().map(|st| st.version.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| s.version.clone());
            let mut line = vec![];
            if !v.is_empty() {
                line.push(f("Synapse {a0}", &[("a0", &v)]));
            }
            line.push(f("Signed in as {a0}", &[("a0", &s.user_id)]));
            texts.append(&widgets::text(&line.join(" · "), &["dim-label", "caption"]));
        }
        None => texts.append(&widgets::text(t("Add your Synapse server to get started."), &["dim-label", "caption"])),
    }
    head.append(&texts);
    body.append(&head);

    if let Some(s) = &server {
        let g = Group::new(None);
        let w = win.clone();
        g.add(&widgets::nav_row(t("Servers"), Some(t("Switch, add or remove Synapse servers")), Some("network-server-symbolic"), move || crate::ui::settings::open_servers(&w)));
        let (id, w) = (s.id.clone(), win.clone());
        g.add(&widgets::switch_row(t("Read-only mode"), Some(t("Hide every action that changes something on this server, and refuse to send one")), Some("view-reveal-symbolic"), s.read_only, move |on| {
            if let Err(e) = servers::update(&id, |s| s.read_only = on) {
                w.toast(&crate::ui::util::humanize(&e));
            }
            session::changed();
        }));
        body.append(&g.root);
    }

    let g = Group::new(None);
    let w = win.clone();
    g.add(&widgets::nav_row(t("Settings"), Some(t("Notifications, privacy and app lock")), Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    body.append(&g.root);

    let g = Group::new(Some(t("About")));
    for (title, sub, icon, url) in [
        (t("Report a bug"), t("Found a problem or have an idea? Open an issue on GitHub"), "dialog-warning-symbolic", ISSUES_URL),
        (t("Source code"), "github.com/VoidedKN0X/SynapseCtrl-Linux", "text-x-generic-symbolic", REPO_URL),
        (t("Licence"), t("GNU General Public License v3.0"), "help-about-symbolic", LICENCE_URL),
    ] {
        let w = win.clone();
        g.add(&widgets::nav_row(title, Some(sub), Some(icon), move || widgets::open_url(&w, url)));
    }
    body.append(&g.root);

    let foot = gtk::Box::new(gtk::Orientation::Vertical, 12);
    foot.set_margin_start(12);
    foot.set_margin_end(12);
    foot.set_margin_top(12);
    let w = win.clone();
    foot.append(&widgets::cta(t("Support SynapseCtrl"), Some("starred-symbolic"), move |_| widgets::open_url(&w, SPONSOR_URL)));
    let center = |s: &str, css: &[&str]| {
        let l = widgets::text(s, css);
        l.set_xalign(0.5);
        l.set_justify(gtk::Justification::Center);
        l
    };
    foot.append(&center(t("SynapseCtrl is free and open source. Sponsor development on GitHub"), &["dim-label", "caption"]));
    foot.append(&center(t("GOOGLE-FREE · TELEMETRY-FREE · ARM64"), &["lock-brand"]));
    foot.append(&center(&format!("SynapseCtrl {} · VKNXWorks", env!("CARGO_PKG_VERSION")), &["mono", "dim-label", "caption"]));
    body.append(&foot);
    body
}
