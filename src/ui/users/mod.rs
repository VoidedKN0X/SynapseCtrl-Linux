// SPDX-License-Identifier: GPL-3.0-only
//! The Users tab (UsersScreen.kt): local users with search, filter and sort, avatars, admin and status
//! tags, last seen and device count; finding an account by e-mail address; creating one.

pub mod create;
pub mod sessions;
pub mod user;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::admin::{AdminUser, UserOrder};
use crate::data::session;
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::parts::{self, Paged};
use crate::ui::widgets;
use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    Active,
    Admins,
    Deactivated,
    Guests,
    All,
}

/// What Synapse accepts as a third-party ID, checked before anything is sent (ThreepidInput).
pub mod threepid {
    /// An e-mail address in lower case, or None when it doesn't look like one.
    pub fn email(typed: &str) -> Option<String> {
        let e = typed.trim().to_lowercase();
        let (local, domain) = e.split_once('@')?;
        let ok = !local.is_empty() && !domain.contains('@') && !e.chars().any(char::is_whitespace) && domain.split_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.ends_with('.') && !b.starts_with('.'));
        ok.then_some(e)
    }

    /// A phone number as digits with the country code and no "+" or leading zeros, or None.
    pub fn phone(typed: &str) -> Option<String> {
        let t = typed.trim();
        if !t.chars().all(|c| c.is_ascii_digit() || "+ -().".contains(c)) {
            return None;
        }
        let digits: String = t.trim_start_matches('+').chars().filter(|c| c.is_ascii_digit()).collect();
        let digits = digits.trim_start_matches('0').to_string();
        (7..=15).contains(&digits.len()).then_some(digits)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn inputs() {
            assert_eq!(super::email(" Alex@Example.org "), Some("alex@example.org".into()));
            assert_eq!(super::email("alex@example"), None);
            assert_eq!(super::email("alex"), None);
            assert_eq!(super::phone("+44 7470 274584"), Some("447470274584".into()));
            assert_eq!(super::phone("12ab"), None);
        }
    }
}

thread_local! {
    static DEVICES: RefCell<HashMap<String, i64>> = RefCell::new(HashMap::new());
}

static DEVICE_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

/// Tags for a user (admin, deactivated, erased, shadow-banned, suspended, locked, guest).
pub fn tags(u: &AdminUser, with_erased_locked: bool) -> Vec<gtk::Label> {
    let mut v = vec![];
    if u.admin {
        v.push(parts::tag(t("Admin"), ""));
    }
    if u.deactivated {
        v.push(parts::tag(t("Deactivated"), "critical"));
    }
    if with_erased_locked && u.erased {
        v.push(parts::tag(t("Erased"), "critical"));
    }
    if u.shadow_banned {
        v.push(parts::tag(t("Shadow-banned"), "warn"));
    }
    if u.suspended {
        v.push(parts::tag(t("Suspended"), "warn"));
    }
    if with_erased_locked && u.locked {
        v.push(parts::tag(t("Locked"), "warn"));
    }
    if u.is_guest {
        v.push(parts::tag(t("Guest"), "muted"));
    }
    v
}

/// One user in a list (UserRow).
pub fn user_row(win: &Window, u: &AdminUser) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.append(&parts::avatar(u.avatar_url.as_deref(), &u.label(), 40));
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    top.append(&gtk::Label::builder().label(u.label()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
    for tg in tags(u, false) {
        top.append(&tg);
    }
    col.append(&top);
    col.append(&gtk::Label::builder().label(&u.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption", "dim-label"]).build());
    let seen = u.last_seen_ts.map(|s| f("seen {a0}", &[("a0", &fmt::relative(s))])).unwrap_or_else(|| t("Never seen").into());
    let line = gtk::Label::builder().label(&seen).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption", "dim-label"]).build();
    col.append(&line);
    b.append(&col);
    // Device counts for the list, a few at a time; a failure just leaves the count out.
    let name = u.name.clone();
    let show = {
        let (line, seen) = (line.clone(), seen.clone());
        move |n: i64| line.set_label(&format!("{seen} · {}", f("{a0} devices", &[("a0", &n)])))
    };
    match DEVICES.with(|d| d.borrow().get(&name).copied()) {
        Some(n) => show(n),
        None => {
            if let Some(c) = session::client() {
                let n2 = name.clone();
                rt::spawn_local(async move {
                    let r = rt::run(async move {
                        let _slot = DEVICE_SLOTS.acquire().await;
                        c.devices(&n2).await.map(|(_, total)| total)
                    })
                    .await;
                    if let Ok(n) = r {
                        DEVICES.with(|d| d.borrow_mut().insert(name, n));
                        show(n);
                    }
                });
            }
        }
    }
    let (w, id) = (win.clone(), u.name.clone());
    parts::list_row(&b, Some(Rc::new(move || user::open(&w, &id))))
}

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let filter = Rc::new(Cell::new(Filter::Active));
    let order = Rc::new(Cell::new(UserOrder::Name));
    let query = Rc::new(RefCell::new(String::new()));

    let w = win.clone();
    let invites = parts::square_button("contact-new-symbolic", t("Invites"), move || crate::ui::invites::open(&w, false));
    let w = win.clone();
    let create = parts::square_button("list-add-symbolic", t("Create user"), move || create::open(&w));
    create.set_visible(!session::read_only());
    let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let title = parts::tab_title(t("Users"), &[invites.upcast(), create.clone().upcast()]);
    // (With the keyboard open on a phone on its side the search field stands at the top.)
    crate::ui::room::only_with(win.widget(), &title);
    head.append(&title);
    let search = parts::search_entry(t("Search name or user ID"));
    head.append(&search);

    let list = {
        let (filter, order, query, win2) = (filter.clone(), order.clone(), query.clone(), win.clone());
        Paged::new(
            move |from| {
                let c = session::client();
                let (fl, ord, q) = (filter.get(), order.get(), query.borrow().trim().to_string());
                Box::pin(async move {
                    let c = c.ok_or(crate::api::ApiError::Locked)?;
                    let newest = matches!(ord, UserOrder::Created | UserOrder::LastSeen);
                    let deactivated = match fl {
                        Filter::Active | Filter::Admins | Filter::Guests => Some(false),
                        Filter::Deactivated => Some(true),
                        Filter::All => None,
                    };
                    let admins = (fl == Filter::Admins).then_some(true);
                    let page = c.users(from, 50, Some(q).filter(|q| !q.is_empty()), deactivated, admins, None, ord, newest).await?;
                    Ok((page.users, page.next_token, page.total))
                })
            },
            move |u: &AdminUser| user_row(&win2, u),
            |n| f("{a0} users", &[("a0", &n)]),
            || widgets::empty("system-users-symbolic", t("No users here"), Some(t("Nobody matches this search and filter."))).upcast(),
        )
    };

    // The search only looks at user IDs and display names; an e-mail address is looked up on its own.
    let find = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let busy = Rc::new(Cell::new(false));
    let show_find = {
        let (find, win, busy) = (find.clone(), win.clone(), busy.clone());
        move |q: &str| {
            while let Some(c) = find.first_child() {
                find.remove(&c);
                crate::ui::release::removed(&c);
            }
            let Some(email) = threepid::email(q) else { return };
            let g = widgets::Group::new(None);
            let (w, e2, busy) = (win.clone(), email.clone(), busy.clone());
            g.add(&widgets::nav_row(t("Find the account with this e-mail address"), Some(&f("Looks up {a0} among the addresses linked to accounts", &[("a0", &email)])), Some("mail-unread-symbolic"), move || {
                if busy.replace(true) {
                    return;
                }
                let Some(c) = session::client() else { return };
                let (w, e3, busy) = (w.clone(), e2.clone(), busy.clone());
                rt::spawn_local(async move {
                    let e4 = e3.clone();
                    let r = rt::run(async move { c.find_by_threepid("email", &e4).await }).await;
                    busy.set(false);
                    match r {
                        Ok(Some(owner)) => user::open(&w, &owner),
                        Ok(None) => w.toast(&f("No account has {a0}", &[("a0", &e3)])),
                        Err(e) => w.toast(&crate::ui::util::humanize(&anyhow::Error::new(e))),
                    }
                });
            }));
            find.append(&g.root);
        }
    };

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let chips_holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    chips_holder.set_hexpand(true);
    {
        let (filter, list) = (filter.clone(), list.clone());
        let chips = widgets::chips(
            vec![(Filter::Active, t("Active").to_string()), (Filter::Admins, t("Admins").into()), (Filter::Deactivated, t("Deactivated").into()), (Filter::Guests, t("Guests").into()), (Filter::All, t("All").into())],
            Some(Filter::Active),
            move |v| {
                filter.set(v);
                // The admin API can't list only guests, so they're picked from each page.
                list.set_filter(if v == Filter::Guests { Some(Box::new(|u: &AdminUser| u.is_guest)) } else { None });
                list.reload();
            },
        );
        chips.set_hexpand(true);
        chips_holder.append(&chips);
    }
    row.append(&chips_holder);
    {
        let (win2, order, list) = (win.clone(), order.clone(), list.clone());
        let sort = parts::square_button("view-sort-descending-symbolic", t("Sort"), move || {
            let (order, list) = (order.clone(), list.clone());
            widgets::choose(
                &win2,
                t("Sort"),
                None,
                vec![(UserOrder::Name, t("User ID").to_string()), (UserOrder::DisplayName, t("Display name").into()), (UserOrder::Created, t("Newest first").into()), (UserOrder::LastSeen, t("Last seen").into())],
                Some(order.get()),
                move |v| {
                    order.set(v);
                    list.reload();
                },
            );
        });
        sort.set_margin_end(14);
        row.append(&sort);
    }
    head.append(&row);
    crate::ui::room::only_with(win.widget(), &row);

    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&parts::connection_banner(win));
    col.append(&find);
    col.append(&list.root);
    col.append(&parts::end_spacer());
    let sc = widgets::scroll(&col);
    {
        let l = list.clone();
        crate::ui::pull::on_pull(&sc, move || l.reload());
    }
    outer.append(&crate::ui::fold::Fold::new(&head, &sc));
    {
        let (query, list) = (query.clone(), list.clone());
        parts::debounce(&search, move |q| {
            show_find(&q);
            query.replace(q);
            list.reload();
        });
    }
    {
        let (l, create) = (list.clone(), create.clone());
        session::watch_active(&outer, move || {
            create.set_visible(!session::read_only());
            l.reload();
        });
    }
    {
        let create = create.clone();
        crate::data::servers::watch(&outer, move || create.set_visible(!session::read_only()));
    }
    // Back from a user page that changed something: show the list as it is now.
    {
        let l = list.clone();
        outer.connect_map(move |_| {
            if DIRTY.with(|d| d.replace(false)) {
                l.reload();
            }
        });
    }
    list.reload();
    outer.upcast()
}

thread_local! {
    static DIRTY: Cell<bool> = const { Cell::new(false) };
}

/// Something about a user changed: the list reloads when it's shown again.
pub fn mark_dirty() {
    DIRTY.with(|d| d.set(true));
    DEVICES.with(|d| d.borrow_mut().clear());
}
