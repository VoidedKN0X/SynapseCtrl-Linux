// SPDX-License-Identifier: GPL-3.0-only
//! The active server, its API client and its connection status (Sessions.kt). Switching servers or
//! changing one rebuilds the client and checks the connection again; every tab watches for that.

use std::cell::RefCell;
use std::rc::Rc;

use crate::api::{ApiError, ServerStatus, Synapse};
use crate::data::servers::{self, Server};
use crate::data::{lock, prefs};
use crate::rt;

/// The active server's last status: what it runs, who's signed in, and whether it can be reached.
#[derive(Clone, Default)]
pub struct Connection {
    pub status: Option<ServerStatus>,
    pub loading: bool,
    pub error: Option<ApiError>,
}

type Watchers = RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>>;

thread_local! {
    static CONNECTION: RefCell<Connection> = RefCell::new(Connection { loading: true, ..Default::default() });
    static GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static ACTIVE_WATCHERS: Watchers = const { RefCell::new(Vec::new()) };
    static CONNECTION_WATCHERS: Watchers = const { RefCell::new(Vec::new()) };
}

/// The server that's open (the saved choice, or the first one).
pub fn active() -> Option<Server> {
    let list = servers::all();
    let id = prefs::load().active_server;
    list.iter().find(|s| s.id == id).cloned().or_else(|| list.first().cloned())
}

/// True while the app is locked and the tokens are sealed: no client until the next unlock. Goes by
/// the settings: looking at the secrets themselves asks the keyring, and the window would wait for that.
pub fn blocked() -> bool {
    !lock::is_open() && servers::seal_policy()
}

/// The API client of the active server, or None (no server, or locked with sealed tokens).
pub fn client() -> Option<Synapse> {
    if blocked() {
        return None;
    }
    active().map(|s| crate::api::client(&s))
}

pub fn connection() -> Connection {
    CONNECTION.with(|a| a.borrow().clone())
}

pub fn read_only() -> bool {
    active().is_none_or(|s| s.read_only)
}

fn call(list: &'static std::thread::LocalKey<Watchers>) {
    let fs: Vec<_> = list.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in fs {
        f();
    }
}

/// Calls `f` when the active server changes (switched, edited, unlocked), while `owner` is alive.
pub fn watch_active(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    ACTIVE_WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

/// Calls `f` when the connection status changes, while `owner` is alive.
pub fn watch_connection(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    CONNECTION_WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

/// Opens server `id`.
pub fn switch_to(id: &str) {
    prefs::update(|p| p.active_server = id.to_string());
    changed();
}

/// The active server changed (or was edited, or the app unlocked): tell the tabs and check again.
pub fn changed() {
    call(&ACTIVE_WATCHERS);
    refresh_status();
}

/// Checks the active server again: who's signed in, admin access and the Synapse version.
pub fn refresh_status() {
    let generation = GEN.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let Some(c) = client() else {
        CONNECTION.with(|a| a.replace(Connection::default()));
        call(&CONNECTION_WATCHERS);
        return;
    };
    CONNECTION.with(|a| a.borrow_mut().loading = true);
    call(&CONNECTION_WATCHERS);
    rt::spawn_local(async move {
        let (id, known) = (c.server().id.clone(), c.server().version.clone());
        let r = rt::run(async move { c.status().await }).await;
        if GEN.with(|g| g.get()) != generation {
            return;
        }
        match r {
            Ok(st) => {
                if !st.version.is_empty() && st.version != known {
                    let v = st.version.clone();
                    let _ = servers::update(&id, move |s| s.version = v);
                }
                CONNECTION.with(|a| a.replace(Connection { status: Some(st), loading: false, error: None }));
            }
            Err(e) => CONNECTION.with(|a| {
                let mut a = a.borrow_mut();
                a.loading = false;
                a.error = Some(e);
            }),
        }
        call(&CONNECTION_WATCHERS);
    });
}

/// A screen loaded the active server's status itself: share it, so the connection stays current.
pub fn report_status(server_id: &str, status: ServerStatus) {
    if active().is_none_or(|s| s.id != server_id) {
        return;
    }
    CONNECTION.with(|a| a.replace(Connection { status: Some(status), loading: false, error: None }));
    call(&CONNECTION_WATCHERS);
}

/// A screen's request failed in a way that may affect the whole connection.
pub fn report_error(e: &anyhow::Error) {
    let Some(api) = e.downcast_ref::<ApiError>() else { return };
    if !api.is_connection_wide() {
        return;
    }
    CONNECTION.with(|a| {
        let mut a = a.borrow_mut();
        a.loading = false;
        a.error = Some(api.clone());
    });
    call(&CONNECTION_WATCHERS);
}
