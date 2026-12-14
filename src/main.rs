// SPDX-License-Identifier: GPL-3.0-only
//! SynapseCtrl for Linux phones: administer your Matrix Synapse server, on GTK4/libadwaita.

mod api;
mod data;
mod fmt;
mod i18n;
mod notify;
mod ntfyctrl;
mod rt;
mod theme;
mod ui;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::gio;

/// Started at login with --background: check and notify without opening the window.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

pub const APP_ID: &str = "com.vknxworks.SynapseCtrl";

/// The app id; test runs (SYNAPSECTRL_TEST=1) have their own, with their own keyring items, so they
/// never talk to the real instance or read its keys.
pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.SynapseCtrl.Test" } else { APP_ID }
}

pub fn test_mode() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("SYNAPSECTRL_TEST").map(|v| !v.is_empty() && v != "0").unwrap_or(false))
}

/// Debug output with SYNAPSECTRL_DEBUG set (never anything secret).
pub fn debug(msg: &str) {
    if std::env::var_os("SYNAPSECTRL_DEBUG").is_some() {
        eprintln!("synapsectrl: {msg}");
    }
}

fn main() -> gtk::glib::ExitCode {
    let _ = rt::rt();
    gio::resources_register_include!("synapsectrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        let p = data::prefs::load();
        theme::init("/com/vknxworks/SynapseCtrl", &p.theme, p.wallpaper_colour, p.reduce_transparency);
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        // A tapped notification: "overview", "reports", "media", …
        let open = gio::SimpleAction::new("open", Some(gtk::glib::VariantTy::STRING));
        let a = app.clone();
        open.connect_activate(move |_, v| {
            if let Some(target) = v.and_then(|v| v.str().map(str::to_owned)) {
                activate(&a, true);
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, &target);
                }
            }
        });
        app.add_action(&open);
        // NtfyCtrl wakes SynapseCtrl for a push or a due check (see ntfyctrl.rs).
        ntfyctrl::install_action(app, notify::on_wake);
        notify::start(app);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        activate(app, !background && !BACKGROUND.swap(false, Ordering::SeqCst));
        // The .desktop actions (Android's app shortcuts): --shortcut invite|users|reports. They only
        // open a screen; the app lock asks first, and an invite token is only made after you confirm it.
        if let Some(i) = args.iter().position(|a| a == "--shortcut" || a == "--open") {
            if let (Some(t), Some(w)) = (args.get(i + 1), ui::window::Window::current()) {
                let target = match t.as_str() {
                    "invite" => "invites/new",
                    other => other,
                };
                ui::open_target(&w, target);
            }
        }
        0.into()
    });
    app.connect_activate(|app| activate(app, !BACKGROUND.swap(false, Ordering::SeqCst)));
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--background") {
        args.remove(i);
        BACKGROUND.store(true, Ordering::SeqCst);
    }
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, show: bool) {
    // Started at login while NtfyCtrl does the background work: start-up already handed over
    // (registration up to date, own autostart entry gone); nothing more to do.
    if !show && ui::window::Window::current().is_none() && ntfyctrl::in_use() {
        return;
    }
    if let Some(w) = ui::window::Window::current() {
        if show {
            w.present();
        }
        return;
    }
    let win = ui::window::Window::new(app);
    win.start();
    if show {
        win.present();
    }
}
