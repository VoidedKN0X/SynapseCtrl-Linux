// SPDX-License-Identifier: GPL-3.0-only
//! Saved Synapse servers (Server.kt, ServerStore.kt). The list is a JSON file in ~/.config/synapsectrl.
//! Server settings are plain; the access token is AES-GCM encrypted with the credentials key from the
//! keyring, and with the app lock on (and background checks off) also sealed with the lock's vault key
//! first. While locked, a sealed token reads as empty. SynapseCtrl only ever talks to exactly the saved
//! address; there is no second or fallback address.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use serde::{Deserialize, Serialize};

use crate::data::{keys, lock, prefs};
use crate::i18n::t;

/// Garbled in a damaged file counts as on: damage doesn't take a protection off. (Missing: from an older version, off.)
fn on_if_garbled<'d, D: serde::Deserializer<'d>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool().unwrap_or(true))
}

/// A saved Synapse server. The access token is never part of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    /// What the user calls it; defaults to the server name (example.org).
    pub name: String,
    /// Base address of Synapse's HTTP listener without a path, e.g. https://chat.example.org or
    /// http://192.168.0.20:8008.
    pub url: String,
    /// The admin account, e.g. @alex:example.org.
    pub user_id: String,
    /// The device of SynapseCtrl's access token; empty when Synapse didn't say.
    pub device_id: String,
    /// SynapseCtrl made the token by logging in (rather than the user pasting one).
    pub token_from_login: bool,
    /// SHA-256 (hex) of the pinned self-signed certificate; "" when trusted normally.
    pub cert_pin: String,
    /// The user allowed plain HTTP for this server (only for addresses on their own network).
    pub allow_http: bool,
    /// Hide every action that changes something on this server, and refuse to send one.
    #[serde(deserialize_with = "on_if_garbled")]
    pub read_only: bool,
    /// Last seen Synapse version, e.g. 1.163.2.
    pub version: String,
}

impl Server {
    pub fn host(&self) -> String {
        url::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(|c| c == '[' || c == ']').to_string())).unwrap_or_else(|| self.url.clone())
    }
    pub fn is_http(&self) -> bool {
        self.url.to_lowercase().starts_with("http://")
    }
    /// The Matrix server name from the user ID (example.org); empty if the ID has none.
    pub fn server_name(&self) -> String {
        self.user_id.split_once(':').map(|(_, s)| s.to_string()).unwrap_or_default()
    }
    /// The letter in the profile picture, or None when the name doesn't start with a letter.
    pub fn initial(&self) -> Option<String> {
        self.name.trim().chars().next().filter(|c| c.is_alphabetic()).map(|c| c.to_uppercase().to_string())
    }
    /// The address as shown: no https://, but http:// stays visible as a warning.
    pub fn display_url(&self) -> String {
        self.url.strip_prefix("https://").unwrap_or(&self.url).to_string()
    }
    /// Whether `user_id` belongs to this server.
    pub fn is_local(&self, user_id: &str) -> bool {
        let sn = self.server_name();
        !sn.is_empty() && user_id.ends_with(&format!(":{sn}"))
    }
}

/// The access token of one server, held in memory only while needed.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secrets {
    pub token: String,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(redacted)")
    }
}

pub mod address {
    use std::net::IpAddr;

    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    pub enum Problem {
        Invalid,
        HttpPublic,
    }

    /// What the user typed → a base URL (ServerAddress.parse). No scheme means HTTPS. A port is kept
    /// when typed, otherwise the standard one. Paths are dropped. Plain http:// is only accepted for
    /// addresses on the user's own network; whether it's used is a separate per-server switch.
    pub fn parse(input: &str) -> Result<String, Problem> {
        let text = input.trim().trim_end_matches('/');
        if text.is_empty() {
            return Err(Problem::Invalid);
        }
        let lower = text.to_lowercase();
        let http = lower.starts_with("http://");
        let has_scheme = http || lower.starts_with("https://");
        if !has_scheme && text.contains("://") {
            return Err(Problem::Invalid);
        }
        let with_scheme = if has_scheme { text.to_string() } else { format!("https://{text}") };
        let parsed = url::Url::parse(&with_scheme).map_err(|_| Problem::Invalid)?;
        let host = parsed.host_str().filter(|h| !h.is_empty()).ok_or(Problem::Invalid)?.to_lowercase();
        let port = parsed.port();
        let scheme = if http { "http" } else { "https" };
        let port_part = port.map(|p| format!(":{p}")).unwrap_or_default();
        let base = format!("{scheme}://{host}{port_part}");
        if http && !is_private_host(&host) {
            return Err(Problem::HttpPublic);
        }
        Ok(base)
    }

    const LOCAL_SUFFIXES: [&str; 5] = [".lan", ".local", ".home.arpa", ".internal", ".ts.net"];

    /// True for addresses that can only be on the user's own network or tailnet: private and
    /// link-local IPv4, Tailscale's 100.64/10, unique-local and link-local IPv6, single-label names and
    /// the .lan, .local, .home.arpa, .internal and .ts.net names. A name must also resolve to a private
    /// address before plain HTTP is used (see [is_private_ip]).
    pub fn is_private_host(host: &str) -> bool {
        let h = host.to_lowercase();
        let h = h.trim_matches(|c| c == '[' || c == ']');
        if let Ok(ip) = h.parse::<IpAddr>() {
            return is_private_ip(&ip);
        }
        if h.chars().all(|c| c.is_ascii_digit() || c == '.') && h.contains('.') {
            return false;
        }
        if !h.contains('.') {
            return !h.is_empty();
        }
        LOCAL_SUFFIXES.iter().any(|s| h.ends_with(s))
    }

    pub fn is_private_ip(ip: &IpAddr) -> bool {
        match ip {
            IpAddr::V4(v) => {
                let o = v.octets();
                o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168) || (o[0] == 169 && o[1] == 254) || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            IpAddr::V6(v) => {
                let s = v.segments();
                (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
            }
        }
    }
}

// ---------------------------------------------------------------- storage

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct File {
    servers: Vec<Server>,
    tokens: BTreeMap<String, String>,
}

static FILE_LOCK: Mutex<()> = Mutex::new(());
/// Servers in read-only mode right now, for the HTTP client on any thread.
static READ_ONLY: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn path() -> std::path::PathBuf {
    prefs::dir().join("servers.json")
}

fn read_file() -> File {
    let mut f: File = crate::intact::load(&path());
    // (Of a damaged row there may be too little left to be a server.)
    f.servers.retain(|s| !s.id.is_empty() && !s.url.is_empty());
    f
}

fn write_file(f: &File) -> anyhow::Result<()> {
    crate::intact::write(&path(), &serde_json::to_vec_pretty(f)?)?;
    sync_read_only(&f.servers);
    Ok(())
}

fn sync_read_only(list: &[Server]) {
    if let Ok(mut r) = READ_ONLY.lock() {
        *r = Some(list.iter().filter(|s| s.read_only).map(|s| s.id.clone()).collect());
    }
}

/// Whether `id` is in read-only mode now (any thread). Read on every request, so switching read-only
/// on also stops clients a screen is still holding.
pub fn is_read_only(id: &str) -> bool {
    if let Ok(r) = READ_ONLY.lock() {
        if let Some(set) = r.as_ref() {
            return set.contains(id);
        }
    }
    let f = read_file();
    sync_read_only(&f.servers);
    f.servers.iter().any(|s| s.id == id && s.read_only)
}

/// Whether tokens are sealed with the app lock when saved: lock on, background checks off (those
/// have to sign in while SynapseCtrl is locked).
pub fn seal_policy() -> bool {
    lock::enabled() && !prefs::read().notify_polling
}

/// The app lock is being turned off: nothing may be sealed with it any more, as its key goes in a moment.
static LEAVING: AtomicBool = AtomicBool::new(false);

/// [LEAVING] for as long as this lives.
struct Leaving;

impl Leaving {
    fn new() -> Leaving {
        LEAVING.store(true, SeqCst);
        Leaving
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        LEAVING.store(false, SeqCst);
    }
}

/// Whether secrets written now are sealed. Asked under [FILE_LOCK], or it can be out of date when they are written.
fn seal_now() -> bool {
    !LEAVING.load(SeqCst) && seal_policy()
}

fn enc(plain: &str, seal: bool) -> anyhow::Result<String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    let inner = if seal { lock::seal(plain).ok_or_else(|| anyhow::Error::new(Locked))? } else { plain.to_string() };
    keys::encrypt_secret(&inner)
}

fn dec(stored: &str) -> String {
    let inner = keys::decrypt_secret(stored);
    if lock::is_sealed(&inner) { lock::open(&inner).unwrap_or_default() } else { inner }
}

fn has_sealed(f: &File) -> bool {
    f.tokens.values().any(|e| !e.is_empty() && lock::is_sealed(&keys::decrypt_secret(e)))
}

/// Saving was refused because the tokens are sealed and SynapseCtrl is locked.
#[derive(Debug)]
pub struct Locked;
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t("SynapseCtrl is locked. Unlock it and try again."))
    }
}
impl std::error::Error for Locked {}

thread_local! {
    static LIST: RefCell<Option<Vec<Server>>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

/// Reads the stored list directly (any thread).
pub fn current() -> Vec<Server> {
    let f = read_file();
    sync_read_only(&f.servers);
    f.servers
}

/// Every saved server, in the order they were added (main thread, cached).
pub fn all() -> Vec<Server> {
    if let Some(l) = LIST.try_with(|l| l.borrow().clone()).ok().flatten() {
        return l;
    }
    let l = current();
    let _ = LIST.try_with(|c| c.replace(Some(l.clone())));
    l
}

pub fn by_id(id: &str) -> Option<Server> {
    all().into_iter().find(|s| s.id == id)
}

/// The decrypted token of `id` (any thread). Empty while sealed and locked.
pub fn secrets(id: &str) -> Secrets {
    let f = read_file();
    Secrets { token: f.tokens.get(id).map(|s| dec(s)).unwrap_or_default() }
}

/// A saved login is there, but the keyring didn't give the key to read it. (After an attempt to read it.)
pub fn unread(id: &str) -> bool {
    keys::credentials_missing() && read_file().tokens.get(id).is_some_and(|e| !e.is_empty())
}

/// Whether a token is saved for `id`, readable or not.
pub fn has_token(id: &str) -> bool {
    read_file().tokens.get(id).is_some_and(|e| !e.is_empty())
}

/// The server's token is sealed and SynapseCtrl is locked, so nothing can sign in to it right now.
pub fn sealed_now(id: &str) -> bool {
    if lock::is_open() {
        return false;
    }
    read_file().tokens.get(id).is_some_and(|e| !e.is_empty() && lock::is_sealed(&keys::decrypt_secret(e)))
}

/// Whether a saved login can still only be read with the lock's key.
pub fn needs_lock() -> bool {
    read_file().tokens.values().any(|e| lock::needs_key(&keys::decrypt_secret(e)))
}

/// Reads the servers again and tells every screen.
pub fn reload() {
    let l = current();
    let _ = LIST.try_with(|c| c.replace(Some(l)));
    let list: Vec<_> = WATCHERS
        .try_with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
            w.iter().filter_map(|(_, f)| f.upgrade()).collect()
        })
        .unwrap_or_default();
    for f in list {
        f();
    }
}

/// Calls `f` whenever the server list changes, while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

fn after_change() {
    crate::api::forget_clients();
    if gtk::glib::MainContext::default().is_owner() {
        reload();
    }
}

/// Adds `server` (a new id when empty) or replaces the one with the same id, with its token, and makes
/// it the active server. Returns it.
pub fn add(mut server: Server, secrets: &Secrets) -> anyhow::Result<Server> {
    if server.id.is_empty() {
        server.id = uuid::Uuid::new_v4().to_string();
    }
    {
        let _g = FILE_LOCK.lock();
        let mut f = read_file();
        let seal = seal_now();
        if seal && !lock::is_open() {
            return Err(Locked.into());
        }
        f.tokens.insert(server.id.clone(), enc(&secrets.token, seal)?);
        match f.servers.iter().position(|s| s.id == server.id) {
            Some(i) => f.servers[i] = server.clone(),
            None => f.servers.push(server.clone()),
        }
        write_file(&f)?;
    }
    prefs::update(|p| p.active_server = server.id.clone());
    after_change();
    Ok(server)
}

/// Changes one server's settings (not its token).
pub fn update(id: &str, change: impl FnOnce(&mut Server)) -> anyhow::Result<()> {
    {
        let _g = FILE_LOCK.lock();
        let mut f = read_file();
        let Some(s) = f.servers.iter_mut().find(|s| s.id == id) else { return Ok(()) };
        change(s);
        write_file(&f)?;
    }
    after_change();
    Ok(())
}

/// Whether the file with the servers can be written now: the same is written again. Asked before a login is ended on
/// its server, so none is ended for a server that then stays here.
pub fn can_save() -> anyhow::Result<()> {
    let _g = FILE_LOCK.lock();
    write_file(&read_file())
}

/// The token as it stands encrypted in the file, for refused.rs.
pub fn stored_token(id: &str) -> String {
    read_file().tokens.remove(id).unwrap_or_default()
}

pub fn remove(id: &str) -> anyhow::Result<()> {
    {
        let _g = FILE_LOCK.lock();
        let mut f = read_file();
        f.servers.retain(|s| s.id != id);
        f.tokens.remove(id);
        // (The last sign-in takes what was kept of a damaged list along.)
        if f.servers.is_empty() && !super::kept_copies::delete(&path()) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        }
        write_file(&f)?;
    }
    crate::data::cache::forget_server(id);
    crate::data::refused::forget(id);
    prefs::update(|p| {
        if p.active_server == id {
            p.active_server.clear();
        }
    });
    after_change();
    Ok(())
}

/// Stores every token again, sealed with the app lock or not, as [seal_policy] says. Only while
/// unlocked (or nothing is sealed), so every token can be read first.
pub fn reseal_all() -> anyhow::Result<()> {
    reseal(seal_now)
}

/// Turns the app lock off with `off` (true: it is off), after storing every secret without it. Whoever writes a secret
/// meanwhile, on any thread, does it without the lock too. Still on: they are sealed again, as before.
pub fn without_lock(off: impl FnOnce() -> bool) -> anyhow::Result<bool> {
    let leaving = Leaving::new();
    reseal(|| false)?;
    let off = off();
    drop(leaving);
    if !off {
        let _ = reseal_all();
    }
    Ok(off)
}

/// `seal`: asked once it is this one's turn, so the last change of the settings counts.
fn reseal(seal: fn() -> bool) -> anyhow::Result<()> {
    // What the keyring can't open now reads as empty: never written back like that, nor taken for unsealed.
    // (Asked before the file's turn is taken: nobody else waits for the keyring's question then.)
    if keys::find(keys::CREDENTIALS, false).is_err() {
        anyhow::bail!("{}", t("Couldn't open the keyring to keep your logins safe."));
    }
    let _g = FILE_LOCK.lock();
    let seal = seal();
    let mut f = read_file();
    if lock::enabled() && !lock::is_open() && has_sealed(&f) {
        return Err(Locked.into());
    }
    let mut changed = false;
    for (_, stored) in f.tokens.iter_mut() {
        if stored.is_empty() || lock::is_sealed(&keys::decrypt_secret(stored)) == seal {
            continue;
        }
        let plain = dec(stored);
        if plain.is_empty() {
            continue;
        }
        *stored = enc(&plain, seal)?;
        changed = true;
    }
    if changed {
        write_file(&f)?;
    }
    crate::api::forget_clients();
    Ok(())
}

/// Removes every server and its token ("Forgot PIN?").
pub fn remove_all() {
    {
        let _g = FILE_LOCK.lock();
        let _ = std::fs::remove_file(path());
        sync_read_only(&[]);
    }
    crate::data::cache::forget_all();
    prefs::update(|p| p.active_server.clear());
    after_change();
}

#[cfg(test)]
mod tests {
    use super::address::{Problem, is_private_host, parse};

    /// Turning the lock off: whoever writes a login meanwhile leaves none behind that only the lock's key can open.
    #[test]
    fn a_login_saved_while_the_lock_goes_off_stays_readable() {
        use super::*;
        let _one = lock::ONE.lock().unwrap_or_else(|e| e.into_inner());
        keys::remember(keys::CREDENTIALS, [3; 32]);
        prefs::update(|p| p.notify_polling = false);
        let save = |token: &str| add(Server { id: "1".into(), url: "https://chat.example.org".into(), ..Default::default() }, &Secrets { token: token.into() });
        let sealed = || read_file().tokens.values().filter(|e| lock::is_sealed(&keys::decrypt_secret(e))).count();
        let saved = || dec(&read_file().tokens["1"]);
        lock::on_with([5; 32]);
        save("first").unwrap();
        assert_eq!(sealed(), 1);

        // It stays on: sealed again, with what came meanwhile.
        let r = without_lock(|| {
            assert_eq!(sealed(), 0);
            save("second").unwrap();
            reseal_all().unwrap();
            // Only what is written goes by it: a locked app doesn't use the logins meanwhile.
            assert!(sealed() == 0 && seal_policy());
            false
        });
        assert!(!r.unwrap() && sealed() == 1 && saved() == "second");

        // It breaks off: the next change of the settings (or unlock) seals them.
        let _ = std::panic::catch_unwind(|| without_lock(|| panic!("a test's own")));
        assert!(sealed() == 0 && seal_now());
        reseal_all().unwrap();
        assert_eq!(sealed(), 1);

        // It goes off, while another thread saves one login after the other.
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !stop.load(SeqCst) {
                    let _ = save("third");
                }
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            let r = without_lock(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                lock::off_now()
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            stop.store(true, SeqCst);
            assert!(r.unwrap());
        });
        assert!(sealed() == 0 && saved() == "third");
        remove("1").unwrap();
    }

    #[test]
    fn addresses() {
        assert_eq!(parse("chat.example.org"), Ok("https://chat.example.org".into()));
        assert_eq!(parse("https://chat.example.org/"), Ok("https://chat.example.org".into()));
        assert_eq!(parse("https://chat.example.org:8448/x"), Ok("https://chat.example.org:8448".into()));
        assert_eq!(parse("192.168.0.20:8008"), Ok("https://192.168.0.20:8008".into()));
        assert_eq!(parse("http://192.168.0.20:8008"), Ok("http://192.168.0.20:8008".into()));
        assert_eq!(parse("http://chat.example.org"), Err(Problem::HttpPublic));
        assert_eq!(parse("http://synapse.lan:8008"), Ok("http://synapse.lan:8008".into()));
        assert_eq!(parse("http://100.101.102.103:8008"), Ok("http://100.101.102.103:8008".into()));
        assert_eq!(parse("ftp://x"), Err(Problem::Invalid));
        assert_eq!(parse(""), Err(Problem::Invalid));
        assert!(is_private_host("[fd7a:115c:a1e0::1]"));
        assert!(is_private_host("synapse"));
        assert!(!is_private_host("8.8.8.8"));
        assert!(!is_private_host("example.org"));
    }

    #[test]
    fn a_garbled_read_only_flag_is_on() {
        let on = |json: &str| {
            let d = std::env::temp_dir().join(format!("synapsectrl-read-only-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let p = d.join("server.json");
            std::fs::write(&p, json).unwrap();
            let s: super::Server = crate::intact::load(&p);
            let _ = std::fs::remove_dir_all(&d);
            assert_eq!(s.id, "a");
            s.read_only
        };
        for x in ["\"tr\"", "null", "7", "{}", "true"] {
            assert!(on(&format!(r#"{{"id":"a","readOnly":{x}}}"#)), "{x}");
        }
        assert!(!on(r#"{"id":"a","readOnly":false}"#) && !on(r#"{"id":"a"}"#));
    }
}
