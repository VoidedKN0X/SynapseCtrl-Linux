// SPDX-License-Identifier: GPL-3.0-only
//! Creates a local account with PUT /_synapse/admin/v2/users/<user_id> (CreateUserScreen.kt). Synapse
//! would change an existing account through the same call, so SynapseCtrl first checks the user ID is free.

use adw::prelude::*;

use crate::api::ApiError;
use crate::api::admin::full_user_id;
use crate::data::session;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::parts;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

fn valid_localpart(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._=-/+".contains(c))
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let server_name = session::active().map(|s| s.server_name()).unwrap_or_default();
    let fields = Group::new(None);
    let user = widgets::entry_row(t("Username"), "");
    user.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE);
    let display = widgets::entry_row(t("Display name (optional)"), "");
    let password = widgets::entry_row(t("Password"), &parts::strong_password());
    password.add_css_class("mono");
    fields.add(&user);
    fields.add(&display);
    fields.add(&password);
    body.append(&fields.root);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_margin_start(18);
    buttons.set_margin_top(6);
    let gen_b = gtk::Button::builder().label(t("Generate")).css_classes(["flat"]).build();
    let copy = gtk::Button::builder().label(t("Copy")).css_classes(["flat"]).build();
    buttons.append(&gen_b);
    buttons.append(&copy);
    body.append(&buttons);
    let admin_g = Group::new(None).with_footer(t("Only make someone a server admin if they need to manage the server too."));
    let admin = widgets::switch_row(t("Server admin"), Some(t("Full access to the admin API and everything on the server")), Some("security-high-symbolic"), false, |_| {});
    admin_g.add(&admin);
    body.append(&admin_g.root);
    let note = widgets::text(t("The account works right away. Give the user ID and password to the person yourself; they can sign in with ChatCtrl or any Matrix app and change the password there."), &["caption", "dim-label"]);
    note.set_margin_start(20);
    note.set_margin_end(20);
    note.set_margin_top(12);
    body.append(&note);
    let create = gtk::Button::builder().label(t("Create user")).css_classes(["cta"]).margin_start(12).margin_end(12).margin_top(16).build();
    body.append(&create);

    let localpart = {
        let user = user.clone();
        move || {
            let raw = user.text().trim().to_lowercase();
            let raw = raw.trim_start_matches('@');
            raw.split(':').next().unwrap_or("").to_string()
        }
    };
    let busy = parts::Busy::default();
    let refresh = {
        let (fields, localpart, password, create, sn, busy) = (fields.clone(), localpart.clone(), password.clone(), create.clone(), server_name.clone(), busy.clone());
        move || {
            let lp = localpart();
            let ok = valid_localpart(&lp);
            let pw = password.text().chars().count();
            let mut footer = if lp.is_empty() {
                t("Lowercase letters, digits and . _ = - / +").to_string()
            } else if !ok {
                t("Only lowercase letters, digits and . _ = - / + are allowed").to_string()
            } else {
                f("The user ID will be {a0}", &[("a0", &full_user_id(&lp, &sn))])
            };
            footer.push('\n');
            footer.push_str(t("At least 8 characters. Copy it before you create the account: it isn't shown again."));
            fields.set_footer(Some(&footer));
            create.set_sensitive(ok && pw >= 8 && !busy.get() && !session::read_only());
        }
    };
    refresh();
    for e in [&user, &password] {
        let r = refresh.clone();
        e.connect_changed(move |_| r());
    }
    {
        let (p, r) = (password.clone(), refresh.clone());
        gen_b.connect_clicked(move |_| {
            p.set_text(&parts::strong_password());
            r();
        });
    }
    {
        let (p, w) = (password.clone(), win.clone());
        copy.connect_clicked(move |_| widgets::copy_secret(&w, &p.text()));
    }
    {
        let (w, lp, sn, display, password, admin, busy) = (win.clone(), localpart.clone(), server_name.clone(), display.clone(), password.clone(), admin.clone(), busy.clone());
        create.connect_clicked(move |_| {
            let Some(c) = session::client() else { return };
            let user_id = full_user_id(&lp(), &sn);
            let (pw, dn, ad) = (password.text().to_string(), display.text().trim().to_string(), admin.is_active());
            let (w2, uid) = (w.clone(), user_id.clone());
            parts::run(
                &w,
                &busy,
                None,
                async move {
                    // The same call would change an existing account: make sure there isn't one.
                    match c.user(&user_id).await {
                        Ok(_) => return Ok(false),
                        Err(ApiError::NotFound(_)) => {}
                        Err(e) => return Err(e),
                    }
                    c.create_user(&user_id, &pw, Some(dn), ad).await?;
                    Ok(true)
                },
                move |created| {
                    if !created {
                        w2.toast(&f("{a0} already exists. Pick another username.", &[("a0", &uid)]));
                        return;
                    }
                    crate::ui::users::mark_dirty();
                    // Replace this screen with the new user's page.
                    w2.pop();
                    let (w3, u3) = (w2.clone(), uid.clone());
                    rt::spawn_local(async move {
                        gtk::glib::timeout_future(std::time::Duration::from_millis(250)).await;
                        crate::ui::users::user::open(&w3, &u3);
                    });
                },
            );
        });
    }
    let (page, _) = widgets::page(t("Create user"), &widgets::scroll(&body));
    win.push(&page);
}
