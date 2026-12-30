// SPDX-License-Identifier: GPL-3.0-only
//! The Rooms tab (RoomsScreen.kt): search, filter (public, empty, large) and sort, with members,
//! encryption, directory and federation tags.

pub mod messages;
pub mod room;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::api::admin::{AdminRoom, RoomOrder};
use crate::data::session;
use crate::i18n::{f, t};
use crate::ui::parts::{self, Paged};
use crate::ui::widgets;
use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    All,
    Public,
    Empty,
    Large,
    /// The rooms that take the most space in the server's database (Synapse's own short list).
    Database,
}

/// Rooms with at least this many members count as large.
const LARGE_ROOM: i64 = 25;

thread_local! {
    static DIRTY: Cell<bool> = const { Cell::new(false) };
}

/// A room changed or was deleted: the list reloads when it's shown again.
pub fn mark_dirty() {
    DIRTY.with(|d| d.set(true));
}

pub fn room_row(win: &Window, r: &AdminRoom) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.append(&parts::avatar(r.avatar.as_deref(), &r.label(), 40));
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    // Large text: the tags stand below the name, on as many lines as they need. Beside it they made the whole page wider
    // than the screen.
    let large = gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304 * 5 / 4);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let tags = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    top.append(&gtk::Label::builder().label(r.label()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
    let tag = |w: gtk::Label| if large { tags.append(&w) } else { top.append(&w) };
    if r.is_space() {
        tag(parts::tag(t("Space"), "muted"));
    }
    if r.public {
        tag(parts::tag(t("Public"), ""));
    }
    if r.encryption.is_some() {
        tag(parts::tag(t("Encrypted"), "muted"));
    }
    if !r.federatable {
        tag(parts::tag(t("Local only"), "muted"));
    }
    col.append(&top);
    if tags.first_child().is_some() {
        col.append(&tags);
    }
    col.append(&gtk::Label::builder().label(r.canonical_alias.clone().unwrap_or_else(|| r.room_id.clone())).attributes(&parts::no_hyphens()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption", "dim-label"]).build());
    let mut line = vec![];
    if let Some(size) = r.db_size {
        line.push(f("about {a0} in the database", &[("a0", &crate::fmt::bytes(size))]));
    }
    line.push(f("{a0} local of {a1} members", &[("a0", &r.joined_local_members), ("a1", &r.joined_members)]));
    if let Some(c) = &r.creator {
        line.push(f("by {a0}", &[("a0", c)]));
    }
    line.push(f("{a0} state events", &[("a0", &r.state_events)]));
    // (Lines break between the facts, not inside "20 state events".)
    let line: Vec<String> = line.iter().map(|x| if x.chars().count() <= 28 { x.replace(' ', "\u{a0}") } else { x.clone() }).collect();
    col.append(&gtk::Label::builder().label(line.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build());
    b.append(&col);
    let (w, id) = (win.clone(), r.room_id.clone());
    parts::list_row(&b, Some(Rc::new(move || room::open(&w, &id))))
}

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let filter = Rc::new(Cell::new(Filter::All));
    let order = Rc::new(Cell::new(RoomOrder::Name));
    let query = Rc::new(RefCell::new(String::new()));
    let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let title = parts::tab_title(t("Rooms"), &[]);
    // (With the keyboard open on a phone on its side the search field stands at the top.)
    crate::ui::room::only_with(win.widget(), &title);
    head.append(&title);
    let search = parts::search_entry(t("Search name, alias or room ID"));
    head.append(&search);
    let list = {
        let (filter, order, query, w) = (filter.clone(), order.clone(), query.clone(), win.clone());
        Paged::new(
            move |from| {
                let c = session::client();
                let (fl, ord, q) = (filter.get(), order.get(), query.borrow().trim().to_string());
                Box::pin(async move {
                    let c = c.ok_or(crate::api::ApiError::Locked)?;
                    if fl == Filter::Database {
                        // One short list from the server, then each room's details beside its size.
                        let sizes = if from.is_some() { vec![] } else { c.database_rooms().await? };
                        let mut rooms = vec![];
                        for (id, size) in sizes {
                            let mut r = c.room(&id).await.unwrap_or_else(|_| AdminRoom { room_id: id.clone(), ..Default::default() });
                            r.db_size = Some(size);
                            if q.is_empty() || [Some(r.room_id.clone()), r.name.clone(), r.canonical_alias.clone()].into_iter().flatten().any(|x| x.to_lowercase().contains(&q.to_lowercase())) {
                                rooms.push(r);
                            }
                        }
                        let n = rooms.len() as i64;
                        return Ok((rooms, None, n));
                    }
                    // Large rooms come biggest first.
                    let ord = if fl == Filter::Large { RoomOrder::Members } else { ord };
                    let page = c.rooms(from, 50, Some(q).filter(|q| !q.is_empty()), ord, (fl == Filter::Public).then_some(true), (fl == Filter::Empty).then_some(true)).await?;
                    // Sorted by size, the first room under the limit means the rest are small too.
                    let next = if fl == Filter::Large && page.rooms.iter().any(|r| r.joined_members < LARGE_ROOM) { None } else { page.next_batch };
                    Ok((page.rooms, next, page.total))
                })
            },
            move |r: &AdminRoom| room_row(&w, r),
            |n| f("{a0} rooms", &[("a0", &n)]),
            || widgets::empty("chat-message-new-symbolic", t("No rooms here"), Some(t("No room matches this search and filter."))).upcast(),
        )
    };
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    {
        let (filter, list) = (filter.clone(), list.clone());
        let chips = widgets::chips(
            vec![(Filter::All, t("All").to_string()), (Filter::Public, t("Public").into()), (Filter::Empty, t("Empty").into()), (Filter::Large, t("Large").into()), (Filter::Database, t("Database").into())],
            Some(Filter::All),
            move |v| {
                filter.set(v);
                list.set_filter(if v == Filter::Large { Some(Box::new(|r: &AdminRoom| r.joined_members >= LARGE_ROOM)) } else { None });
                list.reload();
            },
        );
        chips.set_hexpand(true);
        row.append(&chips);
    }
    {
        let (w, order, list) = (win.clone(), order.clone(), list.clone());
        let sort = parts::square_button("view-sort-descending-symbolic", t("Sort"), move || {
            let (order, list) = (order.clone(), list.clone());
            widgets::choose(
                &w,
                t("Sort"),
                None,
                vec![(RoomOrder::Name, t("Name").to_string()), (RoomOrder::Members, t("Most members").into()), (RoomOrder::LocalMembers, t("Most local members").into()), (RoomOrder::State, t("Most state events").into())],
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
            query.replace(q);
            list.reload();
        });
    }
    {
        let l = list.clone();
        session::watch_active(&outer, move || l.reload());
    }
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
