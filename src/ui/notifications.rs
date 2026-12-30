// SPDX-License-Identifier: GPL-3.0-only
//! Settings › Notifications (NotificationsScreen.kt): background checks, push through your own ntfy
//! server that wakes those checks at once, and what to notify about.

use std::rc::Rc;

use adw::prelude::*;

use crate::data::{prefs, servers};
use crate::i18n::{f, p, t};
use crate::notify::{self, PushState};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

fn update(change: impl FnOnce(&mut prefs::Prefs)) {
    let before = prefs::load().notify_polling;
    let after = prefs::update(change).notify_polling;
    // Background checks on or off changes how the tokens are sealed with the app lock.
    if before != after {
        // (Not here on the window's thread: with a shut keyring it would stand still for up to 15 s.)
        std::thread::spawn(|| {
            let _ = servers::reseal_all();
        });
    }
    notify::apply();
}

/// "ntfy.example.com" → "https://ntfy.example.com"; None when it isn't an http(s) address.
fn normalize_server(raw: &str) -> Option<String> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() {
        return None;
    }
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let u = url::Url::parse(&s).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(|h| h.is_empty()) {
        return None;
    }
    Some(s.trim_end_matches('/').to_string())
}

fn note(text: &str) -> gtk::ListBoxRow {
    let l = widgets::text(text, &["dim-label"]);
    l.set_margin_start(12);
    l.set_margin_end(12);
    l.set_margin_top(10);
    l.set_margin_bottom(10);
    gtk::ListBoxRow::builder().child(&l).activatable(false).build()
}

fn fill(win: &Window, body: &gtk::Box, rebuild: &Rc<dyn Fn()>) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
        crate::ui::release::removed(&c);
    }
    let s = prefs::load();
    let intro = widgets::text(t("Synapse can't send notifications itself, so SynapseCtrl checks your servers in the background and tells you about new event reports, health checks that start failing (discovery, federation, calls), servers that can't be reached, new users and media storage over a limit. Push through ntfy can start that check at once. The checks only read; nothing changes on your servers."), &["dim-label"]);
    intro.set_margin_start(18);
    intro.set_margin_end(18);
    intro.set_margin_top(8);
    body.append(&intro);

    // --- Background checks
    let g = Group::new(Some(t("Background checks"))).with_footer(t("SynapseCtrl checks while it runs; with background checks on it keeps running with the window closed and starts when you log in. The checks only talk to your own Synapse servers. With the app lock on, your admin access tokens stay usable in the background while these checks are on (see Privacy and security)."));
    {
        let r = rebuild.clone();
        g.add(&widgets::switch_row(t("Check in the background"), Some(t("Looks at every saved server and notifies about new problems")), Some("appointment-soon-symbolic"), s.notify_polling, move |on| {
            update(|p| p.notify_polling = on);
            r();
        }));
    }
    {
        let r = rebuild.clone();
        g.add(&widgets::switch_row(t("Run in the background"), Some(t("Keeps SynapseCtrl running after you close it, and starts it when you log in. Off: no checks or push notifications while it's closed.")), Some("system-run-symbolic"), s.run_in_background, move |on| {
            update(|p| p.run_in_background = on);
            r();
        }));
    }
    if s.notify_polling {
        let options = prefs::INTERVALS.iter().map(|m| (*m, p("{n} minute", "{n} minutes", *m as i64, &[]))).collect();
        g.add(&widgets::choice_row(win, t("Check every"), Some("alarm-symbolic"), options, s.notify_interval, |m| update(|p| p.notify_interval = m)));
    }
    for server in servers::all() {
        let st = notify::last_check(&server.id);
        let sub = if st.last_check_at == 0 {
            t("Not checked yet").to_string()
        } else if st.last_result == "ok" {
            f("Last check {a0}", &[("a0", &crate::fmt::relative(st.last_check_at))])
        } else {
            f("Last check {a0} couldn't reach the server", &[("a0", &crate::fmt::relative(st.last_check_at))])
        };
        g.add(&widgets::row(&server.name, Some(&sub), None));
    }
    {
        let w = win.clone();
        g.add(&widgets::button_row(t("Check now"), None, Some("view-refresh-symbolic"), move || {
            notify::check_now();
            w.toast(t("Checking your servers…"));
        }));
    }
    body.append(&g.root);

    // --- Push through ntfy
    let push = Group::new(Some(t("Push through ntfy"))).with_footer(t("Synapse can't push anything itself. Turn this on, copy the push address and let something on your network post to it, like a cron job. Every push makes SynapseCtrl check your servers at once, at most once a minute; what the message says is ignored. The regular background checks keep running as well."));
    {
        let r = rebuild.clone();
        push.add(&widgets::switch_row(t("Check when ntfy pushes"), Some(t("Runs the background check right away whenever something posts to SynapseCtrl's push address")), Some("network-transmit-receive-symbolic"), s.notify_push, move |on| {
            update(|p| {
                p.notify_push = on;
                if on && p.push_topic.is_empty() {
                    p.push_topic = notify::new_topic();
                }
            });
            r();
        }));
    }
    if s.notify_push {
        if !s.notify_polling {
            push.add(&note(t("Turn on Check in the background too: a push only starts that check.")));
        }
        let entry = widgets::entry_row(t("ntfy server"), &s.push_server);
        entry.set_show_apply_button(true);
        entry.set_input_purpose(gtk::InputPurpose::Url);
        {
            let (r, w) = (rebuild.clone(), win.clone());
            entry.connect_apply(move |e| match normalize_server(&e.text()) {
                Some(srv) => {
                    update(|p| {
                        p.push_server = srv;
                        if p.push_topic.is_empty() {
                            p.push_topic = notify::new_topic();
                        }
                    });
                    r();
                }
                None if e.text().trim().is_empty() => {
                    update(|p| p.push_server.clear());
                    r();
                }
                None => w.toast(t("Enter the address of your ntfy server, like https://ntfy.example.com")),
            });
        }
        push.add(&entry);
        if s.push_server.is_empty() {
            push.add(&note(t("Enter your ntfy server above. SynapseCtrl listens on its own topic there, so nothing goes through any other service.")));
        } else if s.notify_polling {
            match notify::push_state() {
                PushState::Unavailable => push.add(&note(t("ntfy temporarily unavailable: its server can't be reached. The push address stays the same and background checks keep running."))),
                PushState::Connecting | PushState::Off => push.add(&note(t("Connecting to your ntfy server…"))),
                PushState::Connected => {}
            }
        }
        if let Some(endpoint) = s.push_endpoint() {
            let (w, e) = (win.clone(), endpoint.clone());
            push.add(&widgets::button_row(t("Push address"), Some(&endpoint), Some("edit-copy-symbolic"), move || widgets::copy(&w, &e)));
            push.add(&note(t("Tap to copy. Treat this address like a password: anyone who has it can make SynapseCtrl check your servers (it never changes anything on them).")));
            let cron = format!("*/5 * * * * curl -fsS -d check '{endpoint}' >/dev/null");
            let (w, c2) = (win.clone(), cron.clone());
            let row = widgets::button_row(t("Example cron job"), Some(&cron), Some("utilities-terminal-symbolic"), move || widgets::copy(&w, &c2));
            row.add_css_class("mono-subtitle");
            push.add(&row);
            let (w, e) = (win.clone(), endpoint.clone());
            push.add(&widgets::button_row(t("Send a test push"), Some(t("Posts to the push address, like a cron job would")), Some("mail-send-symbolic"), move || {
                let (w, e) = (w.clone(), e.clone());
                rt::spawn_local(async move {
                    let ok = rt::run(notify::send_test(e)).await;
                    w.toast(if ok { t("Sent. SynapseCtrl checks your servers when it arrives.") } else { t("Couldn't reach the push address. Is your ntfy server reachable from this phone?") });
                });
            }));
        }
    }
    body.append(&push.root);

    // --- What to notify about
    let ev = Group::new(Some(t("What to notify about"))).with_footer(t("New reports, failing health checks, unreachable servers and new users are on as soon as background checks are. The media limit is up to you."));
    for e in prefs::EVENTS {
        let (label, summary) = notify::event_label(e);
        let r = rebuild.clone();
        ev.add(&widgets::switch_row(label, Some(summary), None, s.event_on(e), move |on| {
            update(|p| {
                if on {
                    p.notify_events.insert(e.to_string());
                } else {
                    p.notify_events.remove(e);
                }
            });
            if e == "MEDIA" {
                r();
            }
        }));
        if e == "MEDIA" && s.event_on(e) {
            let options = prefs::MEDIA_THRESHOLDS.iter().map(|g| (*g, crate::fmt::bytes(*g as i64 * 1_000_000_000))).collect();
            ev.add(&widgets::choice_row(win, t("Media limit"), Some("drive-harddisk-symbolic"), options, s.media_threshold_gb, |g| update(|p| p.media_threshold_gb = g)));
        }
    }
    body.append(&ev.root);
}

/// Opens Settings › Notifications.
pub fn open(win: &Window) {
    let body = widgets::column();
    let holder: Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(std::cell::RefCell::new(None));
    let rebuild: Rc<dyn Fn()> = {
        let (w, b, h) = (win.clone(), body.clone(), holder.clone());
        Rc::new(move || {
            let (w, b, h) = (w.clone(), b.clone(), h.clone());
            // After the switch that asked for it has finished its own signal.
            gtk::glib::idle_add_local_once(move || {
                if let Some(r) = h.borrow().clone() {
                    fill(&w, &b, &r);
                }
            });
        })
    };
    holder.replace(Some(rebuild.clone()));
    fill(win, &body, &rebuild);
    {
        let r = rebuild.clone();
        let last = std::cell::Cell::new((notify::push_state(), notify::checking_now()));
        notify::watch(&body, move || {
            let (was_push, was_checking) = last.get();
            let now = (notify::push_state(), notify::checking_now());
            last.set(now);
            if was_push != now.0 || (was_checking && !now.1) {
                r();
            }
        });
    }
    let (page, _) = widgets::page(t("Notifications"), &widgets::scroll(&body));
    page.connect_hidden(move |_| {
        holder.replace(None);
    });
    win.push(&page);
}
