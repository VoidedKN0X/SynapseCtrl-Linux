// SPDX-License-Identifier: GPL-3.0-only
//! Adds a Synapse server, or changes the address or sign-in of a saved one (SetupScreen.kt,
//! SecurityDialogs.kt).
//!
//! 1. GET /_matrix/client/v3/login (no credentials): shows whether the address is Synapse and offers
//!    password login. An untrusted certificate is shown by its SHA-256 fingerprint to confirm and pin
//!    first; nothing secret has been sent at that point.
//! 2. Password: POST /_matrix/client/v3/login makes a new "SynapseCtrl (Linux)" device and access
//!    token; the password is never stored. Or the user pastes an access token.
//! 3. whoami, then the admin check: the account must be a server admin. A token SynapseCtrl just made
//!    for an account that isn't one is logged out again straight away.
//! 4. The result is shown, and the server is saved on Continue.
//!
//! Only the address typed here is ever used for this server; there is no fallback address.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::api::{ApiError, ServerStatus, Synapse, tls};
use crate::data::servers::{self, Secrets, Server, address};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// The first start (or every server removed): setup fills the screen, no tabs.
pub fn first_page(win: &Window) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    let h = adw::HeaderBar::new();
    h.add_css_class("tab-header");
    h.set_show_title(false);
    tv.add_top_bar(&h);
    tv.set_content(Some(&form(win, None, true)));
    adw::NavigationPage::builder().title("SynapseCtrl").tag("home").child(&tv).build()
}

pub fn open_add(win: &Window) {
    let (p, _) = widgets::page(t("Add server"), &form(win, None, false));
    win.push(&p);
}

pub fn open_edit(win: &Window, id: &str) {
    let Some(s) = servers::by_id(id) else { return };
    let (p, _) = widgets::page(t("Change server"), &form(win, Some(s), false));
    win.push(&p);
}

/// One line about how a server is connected.
pub fn connection_kind(s: &Server) -> &'static str {
    if s.is_http() {
        t("Plain HTTP on your network")
    } else if !s.cert_pin.is_empty() {
        t("Pinned certificate")
    } else {
        t("Certificate trusted by your phone")
    }
}

struct State {
    /// The host a certificate was trusted for in this session (or the saved one), and its pin.
    pinned_host: String,
    pin: String,
    allow_http: bool,
    token_mode: bool,
    busy: bool,
}

fn pin_for(st: &State, base: &str) -> String {
    let host = url::Url::parse(base).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(|c| c == '[' || c == ']').to_string())).unwrap_or_default();
    if base.starts_with("https://") && !st.pinned_host.is_empty() && host.eq_ignore_ascii_case(&st.pinned_host) { st.pin.clone() } else { String::new() }
}

fn host_of(base: &str) -> String {
    url::Url::parse(base).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(|c| c == '[' || c == ']').to_string())).unwrap_or_default()
}

struct Connected {
    server: Server,
    secrets: Secrets,
    status: ServerStatus,
}

fn form(win: &Window, existing: Option<Server>, first: bool) -> gtk::ScrolledWindow {
    let body = widgets::column();
    let existing_secrets = existing.as_ref().map(|s| servers::secrets(&s.id));
    let st = Rc::new(RefCell::new(State {
        pinned_host: existing.as_ref().map(|s| s.host()).unwrap_or_default(),
        pin: existing.as_ref().map(|s| s.cert_pin.clone()).unwrap_or_default(),
        allow_http: existing.as_ref().is_some_and(|s| s.allow_http),
        token_mode: false,
        busy: false,
    }));

    let intro = gtk::Box::new(gtk::Orientation::Vertical, 10);
    if first {
        intro.set_margin_start(22);
        intro.set_margin_end(22);
        intro.set_margin_top(12);
        intro.append(&gtk::Label::builder().label("SynapseCtrl").xalign(0.0).css_classes(["ctrl-wordmark"]).build());
        let icon = gtk::Image::builder().icon_name("network-workgroup-symbolic").pixel_size(32).css_classes(["hero"]).halign(gtk::Align::Start).margin_top(16).build();
        icon.set_size_request(72, 72);
        intro.append(&icon);
        intro.append(&gtk::Label::builder().label(t("Add your Synapse server")).xalign(0.0).wrap(true).css_classes(["title-1"]).build());
        intro.append(&widgets::text(t("Enter the address of your Synapse server and sign in with an account that is a server admin. If /_synapse/admin is only open on your network, use Synapse's LAN address, like http://192.168.0.20:8008."), &["dim-label"]));
        if let Some(why) = crate::ui::backup_whole::why_empty(&servers::path(), false) {
            intro.append(&widgets::text(why, &["error-text"]));
        }
        body.append(&intro);
    }
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).vhomogeneous(false).build();
    {
        let intro = intro.clone();
        stack.connect_visible_child_name_notify(move |s| intro.set_visible(s.visible_child_name().as_deref() != Some("result")));
    }
    let form_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add_named(&form_box, Some("form"));
    body.append(&stack);

    let fields = Group::new(None);
    let addr = widgets::entry_row(t("Address"), existing.as_ref().map(|s| s.url.as_str()).unwrap_or(""));
    addr.set_input_purpose(gtk::InputPurpose::Url);
    addr.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE);
    let name = widgets::entry_row(t("Name (optional)"), existing.as_ref().map(|s| s.name.as_str()).unwrap_or(""));
    fields.add(&addr);
    fields.add(&name);
    form_box.append(&fields.root);

    let seg = gtk::Box::builder().css_classes(["linked"]).homogeneous(true).margin_start(20).margin_end(20).margin_top(14).build();
    let pw_b = gtk::ToggleButton::with_label(t("Password"));
    let tok_b = gtk::ToggleButton::with_label(t("Access token"));
    tok_b.set_group(Some(&pw_b));
    pw_b.set_active(true);
    seg.append(&pw_b);
    seg.append(&tok_b);
    // Large text: the two under each other, or they are wider than the phone.
    if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() as f64 / 98304.0 > 1.35) {
        seg.set_orientation(gtk::Orientation::Vertical);
    }
    form_box.append(&seg);

    let pw_group = Group::new(None);
    let user = widgets::entry_row(t("Admin username"), existing.as_ref().map(|s| s.user_id.as_str()).unwrap_or(""));
    user.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE);
    let password = adw::PasswordEntryRow::builder().title(t("Password")).build();
    crate::ui::hint::fits(&password);
    pw_group.add(&user);
    pw_group.add(&password);
    form_box.append(&pw_group.root);
    let tok_group = Group::new(None).with_footer(t("From an admin account. It will be logged out when you remove this server, so don't paste the token your chat app uses."));
    let token = adw::PasswordEntryRow::builder().title(t("Access token")).build();
    crate::ui::hint::fits(&token);
    tok_group.add(&token);
    form_box.append(&tok_group.root);

    let http_group = Group::new(None).with_footer(t("Only for addresses on your own network or your Tailscale tailnet. A name like synapse.lan or synapse.tailnet-name.ts.net must also point to a private address, or SynapseCtrl won't connect. HTTPS is safer."));
    let http_sw = adw::SwitchRow::builder().title(t("Allow plain HTTP for this server")).subtitle(t("Your admin access token travels unencrypted on your network")).active(st.borrow().allow_http).build();
    http_group.add(&http_sw);
    form_box.append(&http_group.root);

    let error = widgets::text("", &["error-text"]);
    error.set_margin_start(22);
    error.set_margin_end(22);
    error.set_margin_top(10);
    error.set_visible(false);
    form_box.append(&error);
    let connect = gtk::Button::builder().label(t("Connect")).css_classes(["cta"]).margin_start(20).margin_end(20).margin_top(16).build();
    form_box.append(&connect);
    let spinner = adw::Spinner::builder().width_request(24).height_request(24).margin_top(10).visible(false).build();
    form_box.append(&spinner);
    let result_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add_named(&result_box, Some("result"));

    // The saved token is only ever sent to the address it was saved for.
    let can_reuse = {
        let (existing, secrets, addr) = (existing.clone(), existing_secrets.clone(), addr.clone());
        move || existing.as_ref().is_some_and(|e| secrets.as_ref().is_some_and(|s| !s.token.is_empty()) && address::parse(&addr.text()).ok().as_deref() == Some(e.url.as_str()))
    };
    let refresh: Rc<dyn Fn()> = {
        let (st, addr, fields, pw_group, tok_group, user, password, token, connect, http_group, can_reuse) = (st.clone(), addr.clone(), fields.clone(), pw_group.clone(), tok_group.clone(), user.clone(), password.clone(), token.clone(), connect.clone(), http_group.clone(), can_reuse.clone());
        Rc::new(move || {
            let text = addr.text().to_string();
            let parsed = address::parse(&text);
            match (&parsed, text.trim().is_empty()) {
                (_, true) => {
                    fields.set_footer(Some(t("Without http://, SynapseCtrl uses HTTPS. SynapseCtrl only ever connects to the address you enter here.")));
                    addr.remove_css_class("error");
                }
                (Ok(u), _) => {
                    fields.set_footer(Some(&f("Connects to {a0}, and only to this address", &[("a0", u)])));
                    addr.remove_css_class("error");
                }
                (Err(address::Problem::HttpPublic), _) => {
                    fields.set_footer(Some(t("Plain http:// is only allowed for addresses on your own network (like 192.168.x.x, synapse.lan or a Tailscale address), because SynapseCtrl sends your admin access token with every request. Use https:// for this address.")));
                    addr.add_css_class("error");
                }
                (Err(_), _) => {
                    fields.set_footer(Some(t("That doesn't look like a web address.")));
                    addr.add_css_class("error");
                }
            }
            let s = st.borrow();
            let is_http = parsed.as_ref().is_ok_and(|u| u.starts_with("http://"));
            http_group.set_visible(is_http);
            pw_group.set_visible(!s.token_mode);
            tok_group.set_visible(s.token_mode);
            pw_group.set_footer(Some(if can_reuse() { t("Leave empty to keep the current sign-in") } else { t("Used once to log in: SynapseCtrl gets its own access token and never stores the password") }));
            let typed = if s.token_mode { !token.text().trim().is_empty() } else { !user.text().trim().is_empty() && !password.text().is_empty() };
            let ok = !s.busy && parsed.is_ok() && (typed || can_reuse()) && (!is_http || s.allow_http);
            connect.set_sensitive(ok);
            connect.set_label(if s.busy { t("Connecting…") } else { t("Connect") });
        })
    };
    for (b, tm) in [(&pw_b, false), (&tok_b, true)] {
        let (st, r, e) = (st.clone(), refresh.clone(), error.clone());
        b.connect_toggled(move |b| {
            if b.is_active() {
                st.borrow_mut().token_mode = tm;
                e.set_visible(false);
                r();
            }
        });
    }
    for e in [&addr, &user] {
        let (r, err) = (refresh.clone(), error.clone());
        e.connect_changed(move |_| {
            err.set_visible(false);
            r();
        });
    }
    for e in [&password, &token] {
        let r = refresh.clone();
        e.connect_changed(move |_| r());
    }
    {
        let (st, r, w, addr) = (st.clone(), refresh.clone(), win.clone(), addr.clone());
        let guard = Rc::new(std::cell::Cell::new(false));
        http_sw.connect_active_notify(move |sw| {
            if guard.get() {
                return;
            }
            if !sw.is_active() {
                st.borrow_mut().allow_http = false;
                r();
                return;
            }
            guard.set(true);
            sw.set_active(false);
            guard.set(false);
            let host = address::parse(&addr.text()).map(|u| host_of(&u)).unwrap_or_default();
            let d = adw::AlertDialog::new(Some(t("Use plain HTTP?")), Some(&f("SynapseCtrl will talk to {a0} without encryption. Every request carries your admin access token, which can do anything on your server, so anyone who can watch your network could take it over. Only do this on a network you trust.", &[("a0", &host)])));
            d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Allow HTTP"))]);
            d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
            d.set_close_response("cancel");
            let (st, r, sw, guard) = (st.clone(), r.clone(), sw.clone(), guard.clone());
            d.connect_response(None, move |_, resp| {
                if resp == "ok" {
                    st.borrow_mut().allow_http = true;
                    guard.set(true);
                    sw.set_active(true);
                    guard.set(false);
                    r();
                }
            });
            d.present(Some(w.widget()));
        });
    }
    refresh();
    // For testing on a device: SYNAPSECTRL_TEST_SETUP="address,user,password" fills the form.
    if let Ok(v) = crate::hook!("SYNAPSECTRL_TEST_SETUP") {
        let p: Vec<&str> = v.splitn(3, ',').collect();
        if p.len() == 3 {
            addr.set_text(p[0]);
            user.set_text(p[1]);
            password.set_text(p[2]);
        }
    }

    let show_error: Rc<dyn Fn(Option<String>)> = {
        let error = error.clone();
        Rc::new(move |m: Option<String>| {
            error.set_label(m.as_deref().unwrap_or(""));
            error.set_visible(m.is_some());
        })
    };
    let set_busy: Rc<dyn Fn(bool)> = {
        let (st, spinner, refresh) = (st.clone(), spinner.clone(), refresh.clone());
        Rc::new(move |b: bool| {
            st.borrow_mut().busy = b;
            spinner.set_visible(b);
            refresh();
        })
    };
    let connect_fn: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let f: Rc<dyn Fn()> = {
        let (win, st, addr, name, user, password, token, existing, existing_secrets, can_reuse, show_error, set_busy, connect_fn, result_box, stack) =
            (win.clone(), st.clone(), addr.clone(), name.clone(), user.clone(), password.clone(), token.clone(), existing.clone(), existing_secrets.clone(), can_reuse.clone(), show_error.clone(), set_busy.clone(), connect_fn.clone(), result_box.clone(), stack.clone());
        Rc::new(move || {
            let Ok(base) = address::parse(&addr.text()) else { return };
            let host = host_of(&base);
            let s = st.borrow();
            let draft = Server {
                id: existing.as_ref().map(|e| e.id.clone()).unwrap_or_default(),
                name: name.text().trim().to_string(),
                url: base.clone(),
                user_id: existing.as_ref().map(|e| e.user_id.clone()).unwrap_or_default(),
                device_id: existing.as_ref().map(|e| e.device_id.clone()).unwrap_or_default(),
                token_from_login: existing.as_ref().is_none_or(|e| e.token_from_login),
                cert_pin: pin_for(&s, &base),
                allow_http: base.starts_with("http://") && s.allow_http,
                read_only: existing.as_ref().is_some_and(|e| e.read_only),
                version: String::new(),
            };
            enum Cred {
                Password(String, String),
                Token(String),
                Reuse(String),
            }
            let cred = if !s.token_mode && !user.text().trim().is_empty() && !password.text().is_empty() {
                Cred::Password(user.text().trim().to_string(), password.text().to_string())
            } else if s.token_mode && !token.text().trim().is_empty() {
                Cred::Token(token.text().trim().to_string())
            } else if can_reuse() {
                Cred::Reuse(existing_secrets.as_ref().map(|x| x.token.clone()).unwrap_or_default())
            } else {
                return;
            };
            drop(s);
            show_error(None);
            set_busy(true);
            let (win, st, show_error, set_busy, connect_fn, result_box, stack, existing, existing_secrets, password) = (win.clone(), st.clone(), show_error.clone(), set_busy.clone(), connect_fn.clone(), result_box.clone(), stack.clone(), existing.clone(), existing_secrets.clone(), password.clone());
            rt::spawn_local(async move {
                let d2 = draft.clone();
                let r = rt::run(async move {
                    // No credentials yet: is this Synapse, and is the certificate trusted?
                    let offered = Synapse::new(d2.clone(), Some(Secrets::default())).password_login_offered().await?;
                    let mut made: Option<Secrets> = None;
                    let (secrets, from_login) = match cred {
                        Cred::Password(u, p) => {
                            if !offered {
                                return Err(ApiError::NoPasswordLogin);
                            }
                            let (_, tok, _) = Synapse::new(d2.clone(), Some(Secrets::default())).login(&u, &p).await?;
                            let s = Secrets { token: tok };
                            made = Some(s.clone());
                            (s, true)
                        }
                        Cred::Token(t) => (Secrets { token: t }, false),
                        Cred::Reuse(t) => (Secrets { token: t }, d2.token_from_login),
                    };
                    match Synapse::new(d2.clone(), Some(secrets.clone())).status().await {
                        Ok(status) => Ok((secrets, from_login, status)),
                        Err(e) => {
                            // A token made here that turned out unusable (not an admin) is logged out again.
                            if let Some(m) = made {
                                let _ = Synapse::new(d2, Some(m)).logout().await;
                            }
                            Err(e)
                        }
                    }
                })
                .await;
                set_busy(false);
                match r {
                    Ok((secrets, from_login, status)) => {
                        password.set_text("");
                        let mut server = draft.clone();
                        if server.name.is_empty() {
                            server.name = if status.server_name().is_empty() { host.clone() } else { status.server_name() };
                        }
                        server.user_id = status.user_id.clone();
                        server.device_id = status.device_id.clone();
                        server.token_from_login = from_login;
                        server.version = status.version.clone();
                        show_connected(&win, &result_box, &stack, existing.clone(), existing_secrets.clone(), Connected { server, secrets, status });
                    }
                    Err(e @ (ApiError::UntrustedCertificate | ApiError::PinMismatch)) => {
                        let changed = matches!(e, ApiError::PinMismatch);
                        let b3 = base.clone();
                        let cert = rt::run(async move { tokio::task::spawn_blocking(move || tls::fetch_cert(&b3)).await.map_err(|e| anyhow::anyhow!("{e}")).and_then(|r| r) }).await;
                        match cert {
                            Ok(info) => {
                                let (st, cf) = (st.clone(), connect_fn.clone());
                                trust_dialog(&win, &info.clone(), changed, move || {
                                    {
                                        let mut s = st.borrow_mut();
                                        s.pinned_host = info.host.clone();
                                        s.pin = info.sha256.clone();
                                    }
                                    if let Some(c) = cf.borrow().clone() {
                                        c();
                                    }
                                });
                            }
                            Err(_) => show_error(Some(crate::ui::util::error_message(&e, &host))),
                        }
                    }
                    Err(e) => show_error(Some(crate::ui::util::error_message(&e, &host))),
                }
            });
        })
    };
    connect_fn.replace(Some(f.clone()));
    connect.connect_clicked(move |_| f());
    if crate::hook!("SYNAPSECTRL_TEST_SETUP").is_ok() {
        let c = connect.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || c.emit_clicked());
    }
    widgets::scroll(&body)
}

fn show_connected(win: &Window, result_box: &gtk::Box, stack: &gtk::Stack, existing: Option<Server>, existing_secrets: Option<Secrets>, c: Connected) {
    while let Some(ch) = result_box.first_child() {
        result_box.remove(&ch);
        crate::ui::release::removed(&ch);
    }
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    head.set_margin_start(22);
    head.set_margin_end(22);
    head.set_margin_top(16);
    head.append(&gtk::Image::builder().icon_name("network-server-symbolic").pixel_size(48).halign(gtk::Align::Start).css_classes(["accent-text"]).build());
    head.append(&gtk::Label::builder().label(f("Connected to {a0}", &[("a0", &c.server.name)])).xalign(0.0).wrap(true).css_classes(["title-1"]).build());
    head.append(&widgets::text(&f("Synapse {a0}", &[("a0", &c.status.version)]), &["dim-label"]));
    result_box.append(&head);
    let g = Group::new(None);
    g.add(&widgets::row(&c.status.user_id, Some(t("Server admin")), Some("security-high-symbolic")));
    g.add(&widgets::row(&c.server.display_url(), Some(connection_kind(&c.server)), Some(if c.server.is_http() { "channel-insecure-symbolic" } else { "channel-secure-symbolic" })));
    result_box.append(&g.root);
    let g = Group::new(None).with_footer(t("Read-only mode hides every write action and refuses to send one, even if a screen still shows it."));
    let ro = widgets::switch_row(t("Read-only mode"), Some(t("Hide every action that changes something on this server, and refuse to send one")), None, c.server.read_only, |_| {});
    g.add(&ro);
    result_box.append(&g.root);
    let save = widgets::cta(if existing.is_some() { t("Save changes") } else { t("Continue") }, None, |_| {});
    save.set_margin_start(20);
    save.set_margin_end(20);
    save.set_margin_top(14);
    let (w, server, secrets) = (win.clone(), c.server.clone(), c.secrets.clone());
    save.connect_clicked(move |b| {
        let mut s = server.clone();
        s.read_only = ro.is_active();
        b.set_sensitive(false);
        let was_empty = servers::all().is_empty();
        match servers::add(s, &secrets) {
            Ok(saved) => {
                crate::data::session::switch_to(&saved.id);
                // Signed in again with a new token: log the old one out, so it stops working on the server too.
                if let (Some(old), Some(old_secrets)) = (&existing, &existing_secrets) {
                    if !old_secrets.token.is_empty() && old_secrets.token != secrets.token && old.token_from_login {
                        let (o, os) = (old.clone(), old_secrets.clone());
                        rt::spawn_local(async move {
                            let _ = rt::run(async move { Synapse::new(o, Some(os)).logout().await }).await;
                        });
                    }
                }
                if was_empty {
                    // The window swaps setup for the tabs by itself.
                } else if existing.is_some() {
                    w.pop();
                } else {
                    w.nav().pop_to_tag("home");
                    w.select_tab("overview");
                }
            }
            Err(e) => {
                b.set_sensitive(true);
                w.toast(&crate::ui::util::humanize(&e));
            }
        }
    });
    result_box.append(&save);
    stack.set_visible_child_name("result");
    if crate::hook!("SYNAPSECTRL_TEST_SETUP").is_ok() {
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || save.emit_clicked());
    }
}

/// Asks the user to confirm a self-signed certificate by its SHA-256 fingerprint (trust on first use).
fn trust_dialog(win: &Window, cert: &tls::CertInfo, changed: bool, on_trust: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(if changed { t("Certificate changed") } else { t("Trust this certificate?") }), None);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let intro = if changed {
        f("{a0} now presents a different certificate from the one you trusted. Only continue if you replaced or renewed it yourself.", &[("a0", &cert.host)])
    } else {
        f("{a0} uses a certificate your phone doesn't know, like a self-signed certificate.", &[("a0", &cert.host)])
    };
    b.append(&widgets::text(&intro, if changed { &["error-text"] } else { &[] }));
    b.append(&widgets::text(t("Check that this SHA-256 fingerprint matches your certificate (on the server: openssl x509 -in cert.pem -noout -fingerprint -sha256):"), &[]));
    b.append(&gtk::Label::builder().label(tls::pretty(&cert.sha256)).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).xalign(0.0).css_classes(["fingerprint"]).build());
    if !cert.subject.is_empty() {
        b.append(&widgets::text(&f("Issued to: {a0}", &[("a0", &cert.subject)]), &["dim-label", "caption"]));
    }
    b.append(&widgets::text(t("From now on SynapseCtrl only accepts this exact certificate from this server."), &["dim-label", "caption"]));
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Trust"))]);
    d.set_response_appearance("ok", if changed { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on_trust();
        }
    });
    d.present(Some(win.widget()));
    // Testing on a device: SYNAPSECTRL_TEST_TRUST=<fingerprint> trusts exactly that certificate.
    if crate::hook!("SYNAPSECTRL_TEST_TRUST").is_ok_and(|v| v.eq_ignore_ascii_case(&cert.sha256)) {
        let d2 = d.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
            d2.emit_by_name::<()>("response", &[&"ok"]);
            d2.close();
        });
    }
}
