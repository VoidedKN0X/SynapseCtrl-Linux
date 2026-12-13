// SPDX-License-Identifier: GPL-3.0-only
//! Where a user is signed in from and where their notifications go (UserSessionsScreen.kt):
//! GET /_synapse/admin/v1/whois/<user_id> and …/users/<user_id>/pushers. Reads only.

use adw::prelude::*;

use crate::data::session;
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

pub fn open(win: &Window, user_id: &str) {
    let id = user_id.to_string();
    let loader = Loader::new(
        move || {
            let (c, id) = (session::client(), id.clone());
            async move {
                let c = c.ok_or(crate::api::ApiError::Locked)?;
                let (w, p) = tokio::join!(c.whois(&id), c.pushers(&id));
                Ok((w?, p.ok()))
            }
        },
        |(conns, pushers)| {
            let body = widgets::column();
            let g = Group::new(Some(&f("Connections ({a0})", &[("a0", &conns.len())]))).with_footer(t("The IP addresses, times and apps Synapse last saw for each of this account's devices. Synapse keeps these for a limited time."));
            if conns.is_empty() {
                g.add(&widgets::row(t("Synapse has no connections on record for this account"), None, Some("web-browser-symbolic")));
            }
            for c in conns.iter().take(200) {
                let mut lines = vec![if c.device_id.is_empty() { t("No device ID").to_string() } else { c.device_id.clone() }];
                if c.last_seen > 0 {
                    lines.push(format!("{} · {}", fmt::relative(c.last_seen), fmt::date_time(c.last_seen)));
                }
                if !c.user_agent.is_empty() {
                    lines.push(c.user_agent.clone());
                }
                let r = widgets::row(if c.ip.is_empty() { t("Unknown address") } else { &c.ip }, Some(&lines.join("\n")), Some("phone-symbolic"));
                r.set_subtitle_lines(6);
                g.add(&r);
            }
            if conns.len() > 200 {
                g.add(&widgets::row(&f("{a0} more not shown", &[("a0", &(conns.len() - 200))]), None, None));
            }
            body.append(&g.root);
            let g = Group::new(Some(&f("Pushers ({a0})", &[("a0", &pushers.as_ref().map(|p| p.len()).unwrap_or(0))]))).with_footer(t("A pusher is where Synapse sends this account's notifications: an app's push gateway or an e-mail address."));
            match &pushers {
                None => g.add(&widgets::row(t("Couldn't load"), None, None)),
                Some(l) if l.is_empty() => g.add(&widgets::row(t("No pushers: no app or e-mail address gets this account's notifications"), None, Some("preferences-system-notifications-symbolic"))),
                Some(l) => {
                    for p in l {
                        let title = [p.app_display_name.clone(), p.device_display_name.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                        let title = if title.is_empty() { p.app_id.clone() } else { title };
                        let mut lines = vec![];
                        match p.kind.as_str() {
                            "email" => lines.push(t("E-mail").to_string()),
                            "http" => lines.push(t("Push gateway").to_string()),
                            k if !k.is_empty() => lines.push(k.to_string()),
                            _ => {}
                        }
                        if !p.app_id.is_empty() {
                            lines.push(p.app_id.clone());
                        }
                        if let Some(u) = &p.url {
                            lines.push(u.clone());
                        }
                        // For e-mail pushers the push key is the address; for apps it's a long device token, cut short.
                        if !p.pushkey.is_empty() {
                            lines.push(if p.pushkey.chars().count() > 48 { format!("{}…", p.pushkey.chars().take(48).collect::<String>()) } else { p.pushkey.clone() });
                        }
                        let r = widgets::row(&title, Some(&lines.join("\n")), Some("preferences-system-notifications-symbolic"));
                        r.set_subtitle_lines(6);
                        g.add(&r);
                    }
                }
            }
            body.append(&g.root);
            widgets::scroll(&body).upcast()
        },
    );
    let (page, _) = widgets::page(t("Sessions and push"), &loader.stack);
    win.push(&page);
}
