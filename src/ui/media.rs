// SPDX-License-Identifier: GPL-3.0-only
//! Media (MediaScreen.kt, UserMediaScreen.kt): storage per user, each user's files (newest or biggest)
//! with quarantine and delete, purging cached remote media, deleting old or large local media with a
//! count beforehand, and quarantine by media ID.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::admin::{LocalMedia, MediaStats};
use crate::api::{ApiError, Synapse, summary};
use crate::data::session;
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::ui::parts::{self, Busy, Paged};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

const DAY: i64 = 86_400_000;

/// What a local media cleanup would delete, counted from each user's media list beforehand.
struct Estimate {
    files: i64,
    bytes: i64,
    complete: bool,
}

/// Synapse has no dry run, and it also skips media still used as a profile picture or room avatar
/// when "keep" is on, so this is an estimate, not a promise.
async fn estimate(c: &Synapse, before: i64, size_gt: i64) -> Result<Estimate, ApiError> {
    let (mut files, mut bytes, mut complete) = (0, 0, true);
    let (mut from, mut user_pages) = (None, 0);
    loop {
        let stats = c.media_stats(from.clone(), 100).await?;
        for u in &stats.users {
            let (mut mfrom, mut pages) = (None, 0);
            loop {
                let page = c.user_media(&u.user_id, mfrom.clone(), 100, false).await?;
                for m in &page.media {
                    let used = m.last_access_ts.unwrap_or(m.created_ts);
                    if used < before && m.media_length > size_gt {
                        files += 1;
                        bytes += m.media_length;
                    }
                }
                mfrom = page.next_token;
                pages += 1;
                if mfrom.is_none() || pages >= 20 {
                    break;
                }
            }
            if mfrom.is_some() {
                complete = false;
            }
        }
        from = stats.next_token;
        user_pages += 1;
        if from.is_none() || user_pages >= 10 {
            break;
        }
    }
    if from.is_some() {
        complete = false;
    }
    Ok(Estimate { files, bytes, complete })
}

fn days(n: i64) -> String {
    p("{n} day", "{n} days", n, &[])
}

pub fn tab(win: &Window) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let stats_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let w = win.clone();
    let loader = Loader::new(
        || {
            let c = session::client();
            async move { Ok(c.ok_or(ApiError::Locked)?.media_stats(None, 100).await?) }
        },
        move |s: MediaStats| stats_view(&w, &s),
    );
    stats_holder.append(&loader.stack);
    let tools = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&parts::connection_banner(win));
    col.append(&stats_holder);
    col.append(&tools);
    col.append(&parts::end_spacer());
    let sc = widgets::scroll(&col);
    {
        let l = loader.clone();
        crate::ui::pull::on_pull(&sc, move || l.reload());
    }
    outer.append(&crate::ui::fold::Fold::new(&parts::tab_title(t("Media"), &[]), &sc));
    let fill_tools = {
        let (tools, w, l) = (tools.clone(), win.clone(), loader.clone());
        move || {
            while let Some(c) = tools.first_child() {
                tools.remove(&c);
                crate::ui::release::removed(&c);
            }
            if !session::read_only() {
                tools.append(&cleanup(&w, &l));
            }
        }
    };
    fill_tools();
    {
        let (l, f2) = (loader.clone(), fill_tools.clone());
        session::watch_active(&outer, move || {
            f2();
            l.reload();
        });
    }
    {
        let f3 = fill_tools.clone();
        crate::data::servers::watch(&outer, move || f3());
    }
    outer.upcast()
}

fn stats_view(win: &Window, s: &MediaStats) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let bytes: i64 = s.users.iter().map(|u| u.media_length).sum();
    let count: i64 = s.users.iter().map(|u| u.media_count).sum();
    let tiles = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    tiles.set_homogeneous(true);
    tiles.set_margin_start(20);
    tiles.set_margin_end(20);
    tiles.set_margin_top(4);
    tiles.append(&parts::stat_tile(t("Local media"), &fmt::bytes(bytes), Some(&f("{a0} files", &[("a0", &fmt::count(count))]))));
    tiles.append(&parts::stat_tile(t("Uploaders"), &fmt::count(s.total), Some(t("Users with local media"))));
    b.append(&tiles);
    if s.next_token.is_some() {
        let l = widgets::text(t("Totals cover the 100 users with the most media."), &["caption", "dim-label"]);
        l.set_margin_start(20);
        l.set_margin_top(6);
        b.append(&l);
    }
    let g = Group::new(Some(t("By user")));
    for u in s.users.iter().take(30) {
        let (w, id) = (win.clone(), u.user_id.clone());
        let title = u.displayname.clone().unwrap_or_else(|| u.user_id.clone());
        let sub = f("{a0}\n{a1} files · {a2}", &[("a0", &u.user_id), ("a1", &fmt::count(u.media_count)), ("a2", &fmt::bytes(u.media_length))]);
        g.add(&widgets::nav_row(&title, Some(&sub), Some("avatar-default-symbolic"), move || open_user(&w, &id)));
    }
    if s.users.is_empty() {
        g.add(&widgets::row(t("No uploaded media"), None, None));
    }
    b.append(&g.root);
    b.upcast()
}

fn cleanup(win: &Window, stats: &Rc<Loader<MediaStats>>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let busy = Busy::default();
    let server_name = session::active().map(|s| s.server_name()).unwrap_or_default();

    // --- Cached remote media
    let remote_days = Rc::new(Cell::new(30i64));
    let g = Group::new(Some(t("Cached remote media"))).with_footer(t("Copies of files from other servers. Purging only frees space: they're downloaded again when someone opens them."));
    {
        let rd = remote_days.clone();
        g.add(&widgets::choice_row(win, t("Not used for"), None, [7i64, 30, 90, 180, 365].iter().map(|d| (*d, days(*d))).collect(), 30, move |v| rd.set(v)));
    }
    {
        let (w, rd, busy, st) = (win.clone(), remote_days.clone(), busy.clone(), stats.clone());
        g.add(&widgets::button_row(t("Purge cached remote media"), Some(t("Delete copies from other servers nobody opened lately")), Some("network-offline-symbolic"), move || {
            let (w2, rd2, busy, st) = (w.clone(), rd.get(), busy.clone(), st.clone());
            widgets::confirm(&w, t("Purge cached remote media?"), Some(&f("Copies of media from other servers that nobody opened for {a0} are deleted from your server. They're downloaded again if someone opens them.", &[("a0", &days(rd2))])), t("Purge"), true, move || {
                let Some(c) = session::client() else { return };
                let (w3, st) = (w2.clone(), st.clone());
                parts::run(&w2, &busy, None, async move { c.purge_remote_media(fmt::now_ms() - rd2 * DAY).await }, move |n| {
                    w3.toast(&f("{a0} cached files purged", &[("a0", &n)]));
                    st.reload();
                });
            });
        }));
    }
    b.append(&g.root);

    // --- Local media
    let local_days = Rc::new(Cell::new(365i64));
    let local_size = Rc::new(Cell::new(0i64));
    let keep = Rc::new(Cell::new(true));
    let g = Group::new(Some(t("Local media"))).with_footer(t("Files uploaded by people on your server. Synapse decides by when a file was last opened, not when it was uploaded. Deleted files are gone for good: messages that show them get a broken image."));
    {
        let ld = local_days.clone();
        g.add(&widgets::choice_row(win, t("Not used for"), None, [30i64, 90, 180, 365, 730].iter().map(|d| (*d, days(*d))).collect(), 365, move |v| ld.set(v)));
    }
    {
        let ls = local_size.clone();
        let mut opts = vec![(0i64, t("Any size").to_string())];
        opts.extend([1i64, 10, 50, 100].iter().map(|mb| (mb * 1_000_000, fmt::bytes(mb * 1_000_000))));
        g.add(&widgets::choice_row(win, t("Larger than"), None, opts, 0, move |v| ls.set(v)));
    }
    {
        let k = keep.clone();
        g.add(&widgets::switch_row(t("Keep profile pictures"), Some(t("Don't delete avatars of people and rooms")), None, true, move |on| k.set(on)));
    }
    {
        let (w, ld, ls, keep, busy, sn, st) = (win.clone(), local_days.clone(), local_size.clone(), keep.clone(), busy.clone(), server_name.clone(), stats.clone());
        let row = widgets::button_row(t("Delete old local media"), Some(t("Counts what would be deleted first")), Some("user-trash-symbolic"), || {});
        parts::danger(&row);
        let estimating = Rc::new(Cell::new(false));
        let r2 = row.clone();
        row.connect_activated(move |_| {
            if estimating.replace(true) {
                return;
            }
            let Some(c) = session::client() else {
                estimating.set(false);
                return;
            };
            r2.set_title(t("Counting files…"));
            let (dd, size, kp) = (ld.get(), ls.get(), keep.get());
            let before = fmt::now_ms() - dd * DAY;
            let (w2, r3, est, busy, sn, st) = (w.clone(), r2.clone(), estimating.clone(), busy.clone(), sn.clone(), st.clone());
            crate::rt::spawn_local(async move {
                let e = crate::rt::run(async move { estimate(&c, before, size).await }).await.ok();
                est.set(false);
                r3.set_title(t("Delete old local media"));
                let mut lines = vec![f("Local media not opened for {a0} and larger than {a1} will be deleted from your server for good.", &[("a0", &days(dd)), ("a1", &if size > 0 { fmt::bytes(size) } else { t("Any size").to_string() })])];
                lines.push(match &e {
                    Some(e) if e.complete => f("About {a0} files ({a1}) match. Synapse has no dry run, so this is counted from each user's media list.", &[("a0", &fmt::count(e.files)), ("a1", &fmt::bytes(e.bytes))]),
                    Some(e) => f("At least {a0} files ({a1}) match (counted from the first part of the media lists). Synapse has no dry run.", &[("a0", &fmt::count(e.files)), ("a1", &fmt::bytes(e.bytes))]),
                    None => t("The number of matching files couldn't be counted.").into(),
                });
                lines.push(if kp { t("Profile pictures and room avatars are kept.") } else { t("Profile pictures and room avatars are deleted too.") }.into());
                let w3 = w2.clone();
                parts::typed_confirm(&w2, t("Delete old local media?"), &lines.join("\n\n"), &sn, t("Delete"), None, None, move || {
                    let Some(c) = session::client() else { return };
                    let (w4, st) = (w3.clone(), st.clone());
                    let id = c.server().id.clone();
                    parts::run(&w3, &busy, None, async move { c.delete_local_media(before, size, kp).await }, move |n| {
                        // The Overview's media usage is no longer right: add it up again at its next refresh.
                        summary::media_forget(&id);
                        w4.toast(&f("{a0} files deleted", &[("a0", &n)]));
                        st.reload();
                    });
                });
            });
        });
        g.add(&row);
    }
    b.append(&g.root);

    // --- Quarantine
    let g = Group::new(Some(t("Quarantine"))).with_footer(t("Quarantined media stops being served to anyone, but stays on disk. For a whole room or user, use their page."));
    {
        let (w, busy, sn) = (win.clone(), busy.clone(), server_name.clone());
        g.add(&widgets::button_row(t("Quarantine by media ID"), Some(t("One file, from your server or another")), Some("action-unavailable-symbolic"), move || quarantine_by_id(&w, &busy, &sn)));
    }
    b.append(&g.root);
    b
}

/// Takes mxc://server/mediaId, or a media ID on `default_server`.
fn parse_media(text: &str, default_server: &str) -> Option<(String, String)> {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix("mxc://") {
        let (s, m) = rest.split_once('/')?;
        (!s.trim().is_empty() && !m.trim().is_empty()).then(|| (s.to_string(), m.to_string()))
    } else if !t.is_empty() && !t.contains('/') {
        Some((default_server.to_string(), t.to_string()))
    } else {
        None
    }
}

fn quarantine_by_id(win: &Window, busy: &Busy, server_name: &str) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let e = gtk::Entry::builder().placeholder_text(format!("mxc://{server_name}/…")).build();
    crate::ui::hint::fits(&e);
    b.append(&e);
    let d = adw::AlertDialog::new(Some(t("Quarantine by media ID")), Some(t("Paste an mxc:// address, or a media ID from your own server.")));
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("lift", t("Lift quarantine")), ("ok", t("Quarantine"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
    d.set_response_enabled("ok", false);
    d.set_response_enabled("lift", false);
    d.set_close_response("cancel");
    {
        let (d2, sn) = (d.clone(), server_name.to_string());
        e.connect_changed(move |e| {
            let ok = parse_media(&e.text(), &sn).is_some();
            d2.set_response_enabled("ok", ok);
            d2.set_response_enabled("lift", ok);
        });
    }
    let (w, busy, sn) = (win.clone(), busy.clone(), server_name.to_string());
    d.connect_response(None, move |_, r| {
        if r == "cancel" {
            return;
        }
        let quarantine = r == "ok";
        let Some((origin, id)) = parse_media(&e.text(), &sn) else { return };
        let Some(c) = session::client() else { return };
        parts::run(&w, &busy, Some(if quarantine { t("Quarantined") } else { t("Quarantine lifted") }.to_string()), async move { c.set_media_quarantined(&origin, &id, quarantine).await }, |_| {});
    });
    d.present(Some(win.widget()));
}

fn media_icon(ty: Option<&str>) -> &'static str {
    match ty {
        Some(t) if t.starts_with("image/") => "image-x-generic-symbolic",
        Some(t) if t.starts_with("video/") => "video-x-generic-symbolic",
        Some(t) if t.starts_with("audio/") => "audio-x-generic-symbolic",
        _ => "text-x-generic-symbolic",
    }
}

/// Uploaded and last used, for a media row.
fn media_dates(created: i64, last: Option<i64>) -> String {
    f("Uploaded {a0} · last opened {a1}", &[("a0", &fmt::date(created)), ("a1", &last.map(fmt::date).unwrap_or_else(|| t("never").into()))])
}

/// One user's uploaded media, newest or biggest first, with quarantine and delete per file.
pub fn open_user(win: &Window, user_id: &str) {
    let by_size = Rc::new(Cell::new(false));
    let busy = Busy::default();
    let list_cell: Rc<std::cell::RefCell<Option<Rc<Paged<LocalMedia>>>>> = Rc::new(std::cell::RefCell::new(None));
    let list = {
        let (id, bs, w, busy, lc) = (user_id.to_string(), by_size.clone(), win.clone(), busy.clone(), list_cell.clone());
        Paged::new(
            move |from| {
                let (c, id, size) = (session::client(), id.clone(), bs.get());
                Box::pin(async move {
                    let page = c.ok_or(ApiError::Locked)?.user_media(&id, from, 50, size).await?;
                    Ok((page.media, page.next_token, page.total))
                })
            },
            move |m: &LocalMedia| media_row(&w, &busy, m, lc.clone()),
            |n| f("{a0} files", &[("a0", &n)]),
            || widgets::empty("folder-pictures-symbolic", t("No uploaded media"), Some(t("This user hasn't uploaded anything to your server."))).upcast(),
        )
    };
    list_cell.replace(Some(list.clone()));
    let col = widgets::column();
    {
        let (bs, l) = (by_size.clone(), list.clone());
        col.append(&widgets::chips(vec![(false, t("Newest first").to_string()), (true, t("Biggest first").into())], Some(false), move |v| {
            bs.set(v);
            l.reload();
        }));
    }
    col.append(&list.root);
    list.reload();
    let (page, _) = widgets::page(&f("Media of {a0}", &[("a0", &user_id.trim_start_matches('@').split(':').next().unwrap_or_default())]), &widgets::scroll(&col));
    win.push(&page);
}

fn media_row(win: &Window, busy: &Busy, m: &LocalMedia, list: Rc<std::cell::RefCell<Option<Rc<Paged<LocalMedia>>>>>) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let icon = gtk::Image::from_icon_name(media_icon(m.media_type.as_deref()));
    icon.add_css_class(if m.quarantined_by.is_some() { "critical-icon" } else { "dim-label" });
    icon.set_valign(gtk::Align::Start);
    b.append(&icon);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    col.append(&gtk::Label::builder().label(m.upload_name.clone().unwrap_or_else(|| m.media_id.clone())).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build());
    let mut lines = vec![format!("{} · {}", fmt::bytes(m.media_length), m.media_type.clone().unwrap_or_else(|| "?".into())), media_dates(m.created_ts, m.last_access_ts)];
    if let Some(q) = &m.quarantined_by {
        lines.push(f("Quarantined by {a0}", &[("a0", q)]));
    }
    col.append(&gtk::Label::builder().label(lines.join("\n")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption", "dim-label"]).build());
    b.append(&col);
    let (w, busy, m2) = (win.clone(), busy.clone(), m.clone());
    parts::list_row(&b, Some(Rc::new(move || media_sheet(&w, &busy, &m2, list.clone()))))
}

fn media_sheet(win: &Window, busy: &Busy, m: &LocalMedia, list: Rc<std::cell::RefCell<Option<Rc<Paged<LocalMedia>>>>>) {
    let server = session::active();
    let sn = server.as_ref().map(|s| s.server_name()).unwrap_or_default();
    let read_only = server.as_ref().is_none_or(|s| s.read_only);
    let mxc = format!("mxc://{sn}/{}", m.media_id);
    let name = m.upload_name.clone().unwrap_or_else(|| m.media_id.clone());
    let reload = move || {
        let l = list.borrow().clone();
        if let Some(l) = &l {
            l.reload();
        }
    };
    let reload = Rc::new(reload);
    let mut options: Vec<(u8, String)> = vec![(0, t("Copy mxc:// address").into())];
    let quarantined = m.quarantined_by.is_some();
    if !read_only {
        options.push((1, if quarantined { t("Lift quarantine") } else { t("Quarantine") }.into()));
        options.push((2, t("Delete file").into()));
    }
    let (w, busy, m2) = (win.clone(), busy.clone(), m.clone());
    let shown = mxc.clone();
    widgets::choose(win, &name, Some(&shown), options, None, move |v| match v {
        0 => widgets::copy(&w, &mxc),
        1 => {
            // Quarantining or releasing a single file happens at once and can be undone the same way.
            let Some(c) = session::client() else { return };
            let (sn, id, r) = (sn.clone(), m2.media_id.clone(), reload.clone());
            parts::run(&w, &busy, Some(if quarantined { t("Quarantine lifted") } else { t("Quarantined") }.to_string()), async move { c.set_media_quarantined(&sn, &id, !quarantined).await }, move |_| r());
        }
        _ => {
            let (w2, busy, sn, id, r) = (w.clone(), busy.clone(), sn.clone(), m2.media_id.clone(), reload.clone());
            widgets::confirm(&w, &f("Delete {a0}?", &[("a0", &m2.upload_name.clone().unwrap_or_else(|| m2.media_id.clone()))]), Some(&f("This file ({a0}) and its thumbnails are deleted from your server for good. Messages that show it get a broken image or link.", &[("a0", &fmt::bytes(m2.media_length))])), t("Delete"), true, move || {
                let Some(c) = session::client() else { return };
                let (sn, id, r) = (sn.clone(), id.clone(), r.clone());
                let sid = c.server().id.clone();
                parts::run(&w2, &busy, Some(t("Deleted").to_string()), async move { c.delete_media(&sn, &id).await }, move |_| {
                    // The Overview's media usage is no longer right: add it up again at its next refresh.
                    summary::media_forget(&sid);
                    r();
                });
            });
        }
    });
}
