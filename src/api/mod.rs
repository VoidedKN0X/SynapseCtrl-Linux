// SPDX-License-Identifier: GPL-3.0-only
//! Synapse client (SynapseClient.kt, ApiError.kt, HostAllowlist.kt): the admin API (/_synapse/admin/…)
//! and the few Matrix client endpoints it needs (login, whoami, logout, kick, thumbnails). The access
//! token goes in the Authorization header of every request, never in a URL, and is never logged.
//!
//! Every request is built from the saved address, so nothing else can be reached with the token.
//! Redirects are never followed. Plain HTTP is only used for a server on the user's own network with
//! its HTTP switch on, and a host name must then resolve to a private address. Every request that
//! could change something (anything but GET) is checked here, whatever screen asked for it: read-only
//! mode refuses it before anything is sent, and the app lock's "Confirm changes" asks first.

pub mod dial;
pub mod admin;
pub mod health;
pub mod summary;
pub mod json;
#[cfg(test)]
mod live_test;
pub mod tls;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

pub use json::J;

use crate::data::servers::{self, Secrets, Server, address};

pub const USER_AGENT: &str = concat!("SynapseCtrl/", env!("CARGO_PKG_VERSION"), " (Linux)");
/// The device name of the token SynapseCtrl makes when signing in with a password.
pub const DEVICE_NAME: &str = "SynapseCtrl (Linux)";

/// Everything that can go wrong talking to Synapse, sorted into what the user can act on. The detail
/// is Synapse's own wording ("error" in its JSON) when it gave one.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ApiError {
    /// No route, DNS failure, refused or timed out.
    Unreachable(String),
    /// A change went out and no (whole) answer came: it may have been carried out.
    NoAnswer,
    /// The certificate isn't trusted and hasn't been pinned.
    UntrustedCertificate,
    /// The server now presents a different certificate from the pinned one.
    PinMismatch,
    /// Login refused: wrong username or password.
    BadLogin(Option<String>),
    /// 401: the access token is unknown, logged out or expired.
    Unauthorized(Option<String>),
    /// Signed in, but the account isn't a server admin.
    NotAdmin,
    /// 403 for another reason.
    Forbidden(Option<String>),
    /// The client API answers, but /_synapse/admin doesn't (blocked by a proxy, another listener).
    AdminApiUnavailable(u16),
    /// The address answered, but not like Synapse.
    NotSynapse,
    /// Only single sign-on or Matrix Authentication Service logins, no password login.
    NoPasswordLogin,
    /// A redirect (to the host in it, when known); never followed.
    Redirect(Option<String>),
    /// 429: too many requests.
    RateLimited,
    /// Plain HTTP refused: not on the user's own network, or without the server's HTTP switch on.
    CleartextRefused,
    /// Read-only mode: refused before anything was sent.
    ReadOnly,
    /// "Confirm changes" was cancelled: nothing was sent.
    Cancelled,
    /// 404 M_NOT_FOUND.
    NotFound(Option<String>),
    /// Any other error status from Synapse.
    Server(u16, Option<String>),
    /// SynapseCtrl is locked and the token is sealed.
    Locked,
    /// The saved token couldn't be read: the keyring doesn't answer.
    NoKey,
    /// A token is saved, but it can't be opened any more (damaged, or its key is gone).
    LoginGone,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ApiError {}

impl ApiError {
    /// Errors that mean the server (or admin access) can't be used at all right now.
    pub fn is_connection_wide(&self) -> bool {
        matches!(
            self,
            ApiError::Unreachable(_) | ApiError::Unauthorized(_) | ApiError::NotAdmin | ApiError::AdminApiUnavailable(_) | ApiError::PinMismatch | ApiError::UntrustedCertificate | ApiError::CleartextRefused | ApiError::Redirect(_) | ApiError::NotSynapse | ApiError::NoKey | ApiError::LoginGone
        )
    }

    pub fn from_reqwest(e: &reqwest::Error) -> ApiError {
        if let Some(t) = tls_problem(e) {
            return t;
        }
        let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
        while let Some(c) = cur {
            if c.to_string().contains(PRIVATE_ONLY) {
                return ApiError::CleartextRefused;
            }
            cur = c.source();
        }
        ApiError::Unreachable(if e.is_timeout() { "timeout".into() } else if e.is_connect() { "connect".into() } else { "io".into() })
    }

    /// The same for a change: only a connection that couldn't be made says that it wasn't carried out.
    fn of_change(e: &reqwest::Error) -> ApiError {
        match ApiError::from_reqwest(e) {
            ApiError::Unreachable(_) if !e.is_connect() && !e.is_builder() => ApiError::NoAnswer,
            e => e,
        }
    }
}

/// A certificate problem somewhere in `e`'s causes.
pub fn tls_problem(e: &(dyn std::error::Error + 'static)) -> Option<ApiError> {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(c) = cur {
        let text = c.to_string();
        if text.contains(tls::PIN_MISMATCH) {
            return Some(ApiError::PinMismatch);
        }
        if let Some(r) = c.downcast_ref::<rustls::Error>() {
            return Some(match r {
                rustls::Error::General(g) if g.contains(tls::PIN_MISMATCH) => ApiError::PinMismatch,
                rustls::Error::InvalidCertificate(_) => ApiError::UntrustedCertificate,
                _ => ApiError::Unreachable("tls".into()),
            });
        }
        if text.contains("invalid peer certificate") || text.contains("UnknownIssuer") {
            return Some(ApiError::UntrustedCertificate);
        }
        cur = c.source();
    }
    None
}

// ---------------------------------------------------------------- private-only DNS

const PRIVATE_ONLY: &str = "plain HTTP only to private addresses";

/// For plain-HTTP servers given by name (synapse.lan): only private addresses are used, so a name that
/// resolves to a public address never receives the token unencrypted.
struct PrivateOnly;

impl reqwest::dns::Resolve for PrivateOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let all = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let private: Vec<std::net::SocketAddr> = all.filter(|a| address::is_private_ip(&a.ip())).collect();
            if private.is_empty() {
                return Err(Box::<dyn std::error::Error + Send + Sync>::from(PRIVATE_ONLY));
            }
            Ok(Box::new(private.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

pub fn http_client(server: &Server, read_timeout: u64) -> reqwest::Client {
    let mut b = reqwest::Client::builder()
        .referer(false)
        .use_preconfigured_tls(tls::client_config(if server.cert_pin.is_empty() { None } else { Some(server.cert_pin.clone()) }))
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(read_timeout))
        .redirect(reqwest::redirect::Policy::none());
    if server.is_http() {
        b = b.dns_resolver(Arc::new(PrivateOnly));
    }
    b.build().expect("http client")
}

// ---------------------------------------------------------------- clients

/// Which API a request goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// /_synapse/admin/v<n>/…
    Admin(u8),
    /// /_matrix/client/v3/…
    Client,
    /// /_matrix/client/v1/media/… (authenticated media: thumbnails).
    Media,
}

struct Inner {
    server: Server,
    base: url::Url,
    http: reqwest::Client,
    secrets: Mutex<Option<Secrets>>,
    /// Background checks: refuse every change, whatever the server's setting.
    force_read_only: bool,
}

/// The API of one saved (or about to be saved) server.
#[derive(Clone)]
pub struct Synapse(Arc<Inner>);

static CLIENTS: Mutex<Option<HashMap<String, Synapse>>> = Mutex::new(None);

/// Forgets every client (the app locked, or servers or tokens changed).
pub fn forget_clients() {
    if let Ok(mut c) = CLIENTS.lock() {
        *c = None;
    }
}

/// The client for a saved server, kept while the server is unchanged.
pub fn client(server: &Server) -> Synapse {
    let mut guard = CLIENTS.lock().expect("clients");
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(c) = map.get(&server.id) {
        if c.0.server == *server {
            return c.clone();
        }
    }
    let c = Synapse::new(server.clone(), None);
    map.insert(server.id.clone(), c.clone());
    c
}

/// Builds a query from pairs, leaving out the ones without a value.
pub fn query(pairs: &[(&str, Option<String>)]) -> Vec<(String, String)> {
    pairs.iter().filter_map(|(k, v)| v.clone().map(|v| (k.to_string(), v))).collect()
}

/// Who's signed in and which Synapse it is (ServerStatus).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerStatus {
    pub version: String,
    pub user_id: String,
    pub device_id: String,
}

impl ServerStatus {
    pub fn server_name(&self) -> String {
        self.user_id.split_once(':').map(|(_, s)| s.to_string()).unwrap_or_default()
    }
}

impl Synapse {
    /// A client for `server`. `secrets` given for a draft (setup, before saving); otherwise read from
    /// the store on first use.
    pub fn new(server: Server, secrets: Option<Secrets>) -> Synapse {
        Self::build(server, secrets, false)
    }

    /// For the background checks: reads the token straight from storage and refuses to send any change.
    pub fn background(server: &Server) -> Synapse {
        Self::build(server.clone(), None, true)
    }

    fn build(server: Server, secrets: Option<Secrets>, force_read_only: bool) -> Synapse {
        let base = url::Url::parse(&server.url).unwrap_or_else(|_| url::Url::parse("https://invalid.").expect("url"));
        Synapse(Arc::new(Inner { http: http_client(&server, 30), base, server, secrets: Mutex::new(secrets), force_read_only }))
    }

    pub fn server(&self) -> &Server {
        &self.0.server
    }

    fn token(&self) -> String {
        crate::rt::aside(|| self.read_token())
    }

    fn read_token(&self) -> String {
        let mut g = self.0.secrets.lock().expect("secrets");
        if g.is_none() && !self.0.server.id.is_empty() {
            let s = servers::secrets(&self.0.server.id);
            if s.token.is_empty() {
                return String::new();
            }
            *g = Some(s);
        }
        g.as_ref().map(|s| s.token.clone()).unwrap_or_default()
    }

    pub fn url(&self, api: Api, segments: &[&str], query: &[(String, String)]) -> url::Url {
        let mut u = self.0.base.clone();
        {
            let mut seg = u.path_segments_mut().expect("base");
            seg.clear();
            match api {
                Api::Admin(v) => {
                    seg.push("_synapse").push("admin").push(&format!("v{v}"));
                }
                Api::Client => {
                    seg.push("_matrix").push("client").push("v3");
                }
                Api::Media => {
                    seg.push("_matrix").push("client").push("v1").push("media");
                }
            }
            for s in segments {
                seg.push(s);
            }
        }
        if !query.is_empty() {
            let mut q = u.query_pairs_mut();
            for (k, v) in query {
                q.append_pair(k, v);
            }
        }
        u
    }

    fn check_scheme(&self) -> Result<(), ApiError> {
        if self.0.server.is_http() && !(self.0.server.allow_http && address::is_private_host(&self.0.server.host())) {
            return Err(ApiError::CleartextRefused);
        }
        Ok(())
    }

    fn read_only(&self) -> bool {
        self.0.force_read_only || (!self.0.server.id.is_empty() && servers::is_read_only(&self.0.server.id)) || (self.0.server.id.is_empty() && self.0.server.read_only)
    }

    pub async fn get(&self, api: Api, segments: &[&str], query: &[(String, String)]) -> Result<Value, ApiError> {
        self.call(reqwest::Method::GET, api, segments, query, None, true).await
    }

    pub async fn post(&self, api: Api, segments: &[&str], body: Option<Value>, query: &[(String, String)]) -> Result<Value, ApiError> {
        self.call(reqwest::Method::POST, api, segments, query, Some(body.unwrap_or_else(|| json!({}))), true).await
    }

    pub async fn put(&self, api: Api, segments: &[&str], body: Option<Value>) -> Result<Value, ApiError> {
        self.call(reqwest::Method::PUT, api, segments, &[], Some(body.unwrap_or_else(|| json!({}))), true).await
    }

    pub async fn delete(&self, api: Api, segments: &[&str], body: Option<Value>) -> Result<Value, ApiError> {
        self.call(reqwest::Method::DELETE, api, segments, &[], body, true).await
    }

    async fn call(&self, method: reqwest::Method, api: Api, segments: &[&str], query: &[(String, String)], body: Option<Value>, auth: bool) -> Result<Value, ApiError> {
        let write = method != reqwest::Method::GET;
        self.raw(method, api, segments, query, body, auth, write).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn raw(&self, method: reqwest::Method, api: Api, segments: &[&str], query: &[(String, String)], body: Option<Value>, auth: bool, write: bool) -> Result<Value, ApiError> {
        // Read-only mode is enforced here, for every request that could change something.
        if write && self.read_only() {
            return Err(ApiError::ReadOnly);
        }
        if write && !crate::data::lock::confirm_change().await {
            return Err(ApiError::Cancelled);
        }
        self.check_scheme()?;
        let token = if auth { self.token() } else { String::new() };
        if auth && token.is_empty() {
            return Err(if crate::data::lock::enabled() && !crate::data::lock::is_open() && servers::sealed_now(&self.0.server.id) { ApiError::Locked } else if servers::unread(&self.0.server.id) { ApiError::NoKey } else if servers::has_token(&self.0.server.id) { ApiError::LoginGone } else { ApiError::Unauthorized(None) });
        }
        let u = self.url(api, segments, query);
        let mut req = self.0.http.request(method.clone(), u).header("Accept", "application/json");
        if method != reqwest::Method::GET {
            match &body {
                Some(b) => req = req.header("Content-Type", "application/json").body(serde_json::to_vec(b).unwrap_or_default()),
                None => req = req.body(Vec::<u8>::new()),
            }
        }
        if auth {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        answer(req, api, write).await
    }

    /// Raw bytes of an authenticated media download (a thumbnail), at most `max` bytes. Ok(None) when
    /// the server has none; Err when it couldn't be asked.
    pub async fn bytes(&self, segments: &[&str], query: &[(String, String)], max: usize) -> Result<Option<Vec<u8>>, ApiError> {
        self.check_scheme()?;
        let token = self.token();
        if token.is_empty() {
            return Ok(None);
        }
        let u = self.url(Api::Media, segments, query);
        let r = self.0.http.get(u).header("Authorization", format!("Bearer {token}")).send().await.map_err(|e| ApiError::from_reqwest(&e))?;
        if !r.status().is_success() || r.content_length().is_some_and(|l| l as usize > max) {
            return Ok(None);
        }
        let b = r.bytes().await.map_err(|e| ApiError::from_reqwest(&e))?;
        Ok(if b.len() <= max { Some(b.to_vec()) } else { None })
    }

    // ---------------------------------------------------------------- sign-in

    /// GET /_matrix/client/v3/login without a token: whether password login is offered.
    pub async fn password_login_offered(&self) -> Result<bool, ApiError> {
        let v = self.raw(reqwest::Method::GET, Api::Client, &["login"], &[], None, false, false).await?;
        if !v.is_object() {
            return Err(ApiError::NotSynapse);
        }
        Ok(v.a("flows").iter().any(|f| f.s("type").as_deref() == Some("m.login.password")))
    }

    /// POST /_matrix/client/v3/login with a username (or full user ID) and password. Makes a new
    /// device with its own access token; the password is never stored. Returns (user ID, token, device).
    pub async fn login(&self, user: &str, password: &str) -> Result<(String, String, String), ApiError> {
        let body = json!({
            "type": "m.login.password",
            "identifier": {"type": "m.id.user", "user": user},
            "password": password,
            "initial_device_display_name": DEVICE_NAME,
        });
        let v = match self.raw(reqwest::Method::POST, Api::Client, &["login"], &[], Some(body), false, false).await {
            Err(ApiError::Forbidden(d)) => return Err(ApiError::BadLogin(d)),
            r => r?,
        };
        let (uid, tok) = (v.s("user_id").unwrap_or_default(), v.s("access_token").unwrap_or_default());
        if uid.is_empty() || tok.is_empty() {
            return Err(ApiError::NotSynapse);
        }
        Ok((uid, tok, v.s("device_id").unwrap_or_default()))
    }

    /// GET /_matrix/client/v3/account/whoami: whose token this is. Returns (user ID, device ID).
    pub async fn whoami(&self) -> Result<(String, String), ApiError> {
        let v = self.get(Api::Client, &["account", "whoami"], &[]).await?;
        let uid = v.s("user_id").unwrap_or_default();
        if uid.is_empty() {
            return Err(ApiError::NotSynapse);
        }
        Ok((uid, v.s("device_id").unwrap_or_default()))
    }

    /// GET /_synapse/admin/v1/users/<user_id>/admin: Synapse only answers this for admins.
    pub async fn require_admin(&self, user_id: &str) -> Result<(), ApiError> {
        match self.get(Api::Admin(1), &["users", user_id, "admin"], &[]).await {
            Ok(v) if v.b("admin") == Some(true) => Ok(()),
            Ok(_) | Err(ApiError::Forbidden(_)) => Err(ApiError::NotAdmin),
            Err(e) => Err(e),
        }
    }

    /// GET /_synapse/admin/v1/server_version.
    pub async fn server_version(&self) -> Result<String, ApiError> {
        Ok(self.get(Api::Admin(1), &["server_version"], &[]).await?.s("server_version").unwrap_or_default())
    }

    /// Who's signed in, that it's a server admin, and the Synapse version, with reads only.
    pub async fn status(&self) -> Result<ServerStatus, ApiError> {
        let (user_id, device_id) = self.whoami().await?;
        self.require_admin(&user_id).await?;
        let version = self.server_version().await?;
        if version.is_empty() {
            return Err(ApiError::NotSynapse);
        }
        Ok(ServerStatus { version, user_id, device_id })
    }

    /// POST /_matrix/client/v3/logout: invalidates this token. Sent when a server is removed, even in
    /// read-only mode, because it only ends SynapseCtrl's own session.
    pub async fn logout(&self) -> Result<(), ApiError> {
        self.raw(reqwest::Method::POST, Api::Client, &["logout"], &[], Some(json!({})), true, false).await.map(|_| ())
    }
}

/// Sends a request, once, and reads the answer. `write`: it changes something on the server.
async fn answer(req: reqwest::RequestBuilder, api: Api, write: bool) -> Result<Value, ApiError> {
    let failed = if write { ApiError::of_change } else { ApiError::from_reqwest };
    parse(req.send().await.map_err(|e| failed(&e))?, api, failed).await
}

/// Reads a Synapse response: the JSON on success, an ApiError otherwise (`failed`: when it breaks off).
async fn parse(r: reqwest::Response, api: Api, failed: fn(&reqwest::Error) -> ApiError) -> Result<Value, ApiError> {
    let code = r.status().as_u16();
    let location = r.headers().get("Location").and_then(|l| l.to_str().ok()).map(str::to_string);
    let req_url = r.url().clone();
    let retry = r.headers().get("Retry-After").is_some();
    let _ = retry;
    let text = r.text().await.map_err(|e| failed(&e))?;
    let trimmed = text.trim_start();
    let looks_json = trimmed.starts_with('{') || trimmed.starts_with('[');
    let ok = (200..300).contains(&code);
    let err: Option<Value> = if looks_json && !ok { serde_json::from_str::<Value>(&text).ok().filter(|v| v.is_object()) } else { None };
    let detail = err.as_ref().and_then(|e| e.s("error")).filter(|d| !d.trim().is_empty()).map(|d| d.chars().take(300).collect::<String>());
    let errcode = err.as_ref().and_then(|e| e.s("errcode")).unwrap_or_default();
    if (300..400).contains(&code) {
        return Err(ApiError::Redirect(location.and_then(|l| req_url.join(&l).ok()).and_then(|u| u.host_str().map(str::to_string))));
    }
    if matches!(api, Api::Admin(_)) && !ok && err.is_none() {
        return Err(ApiError::AdminApiUnavailable(code));
    }
    if matches!(api, Api::Admin(_)) && code == 404 && errcode == "M_UNRECOGNIZED" {
        return Err(ApiError::AdminApiUnavailable(code));
    }
    match code {
        // (Without Synapse's own words it's a proxy or VPN page in between: that says nothing about the token.)
        401 if !errcode.is_empty() => return Err(ApiError::Unauthorized(detail)),
        403 => return Err(ApiError::Forbidden(detail)),
        404 if errcode == "M_NOT_FOUND" => return Err(ApiError::NotFound(detail)),
        429 => return Err(ApiError::RateLimited),
        _ => {}
    }
    if !ok && err.is_none() {
        return Err(ApiError::NotSynapse);
    }
    if !ok {
        return Err(ApiError::Server(code, detail));
    }
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    if !looks_json {
        return Err(ApiError::NotSynapse);
    }
    serde_json::from_str(&text).map_err(|_| ApiError::NotSynapse)
}

#[cfg(test)]
mod read_only_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A stand-in server on loopback that counts the requests it gets and answers `{}`.
    fn counting_server() -> (String, Arc<AtomicUsize>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // "localhost": a name without dots counts as this network (plain HTTP is allowed there).
        let url = format!("http://localhost:{}", l.local_addr().unwrap().port());
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let _ = c.read(&mut buf);
                h.fetch_add(1, Ordering::SeqCst);
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
            }
        });
        (url, hits)
    }

    fn draft(url: &str, read_only: bool) -> Server {
        Server { url: url.to_string(), user_id: "@admin:example.org".into(), allow_http: true, read_only, ..Default::default() }
    }

    fn secrets() -> Option<Secrets> {
        Some(Secrets { token: "syt_test".into() })
    }

    /// Read-only mode refuses every request that could change something before anything is sent:
    /// the stand-in server never hears of it. Reading still works.
    #[test]
    fn read_only_sends_no_change() {
        let (url, hits) = counting_server();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let s = Synapse::new(draft(&url, true), secrets());
            let refused = |r: Result<Value, ApiError>| matches!(r, Err(ApiError::ReadOnly));
            assert!(refused(s.post(Api::Admin(1), &["deactivate", "@anna:example.org"], Some(json!({"erase": true})), &[]).await));
            assert!(refused(s.put(Api::Admin(2), &["users", "@anna:example.org"], Some(json!({"admin": true}))).await));
            assert!(refused(s.delete(Api::Admin(2), &["rooms", "!room:example.org"], Some(json!({"purge": true}))).await));
            assert!(matches!(s.deactivate("@anna:example.org", true).await, Err(ApiError::ReadOnly)));
            assert!(matches!(s.delete_room("!room:example.org", true, true, None, None, None).await, Err(ApiError::ReadOnly)));
            assert!(matches!(s.purge_history("!room:example.org", 0, true).await, Err(ApiError::ReadOnly)));
            assert!(matches!(s.reset_password("@anna:example.org", "new-password-1", true).await, Err(ApiError::ReadOnly)));
            assert_eq!(hits.load(Ordering::SeqCst), 0, "a refused change must not reach the server");
            // Reading isn't refused as a change (here it ends at the plain-HTTP rule: a name that turns
            // out to be this phone itself isn't "your network"), and that too before anything is sent.
            assert!(matches!(s.get(Api::Admin(1), &["server_version"], &[]).await, Err(ApiError::CleartextRefused)));
            assert_eq!(hits.load(Ordering::SeqCst), 0);

            // The background checks' client never changes anything, whatever the server's switch says.
            let b = Synapse::background(&draft(&url, false));
            assert!(refused(b.post(Api::Admin(1), &["purge_history", "!room:example.org"], None, &[]).await));
            assert!(refused(b.delete(Api::Admin(1), &["event_reports", "7"], None).await));
            assert_eq!(hits.load(Ordering::SeqCst), 0);
        });
    }

    /// A change without a whole answer may have been carried out, and it goes out once; what only asks is not reached.
    #[tokio::test]
    async fn no_answer_to_a_change_is_unknown() {
        for said in ["", "HTTP/1.1 200 OK\r\nContent-Length: 90\r\n\r\n{\"id\""] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let (url, hits) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(AtomicUsize::new(0)));
            let h = hits.clone();
            std::thread::spawn(move || {
                for mut c in l.incoming().flatten() {
                    let _ = c.read(&mut [0u8; 4096]);
                    h.fetch_add(1, Ordering::SeqCst);
                    let _ = c.write_all(said.as_bytes());
                }
            });
            let http = reqwest::Client::new();
            let e = answer(http.post(&url), Api::Admin(1), true).await;
            assert!(matches!(e, Err(ApiError::NoAnswer)), "{e:?}");
            assert_eq!(hits.load(Ordering::SeqCst), 1);
            let e = answer(http.get(&url), Api::Admin(1), false).await;
            assert!(matches!(e, Err(ApiError::Unreachable(_))), "{e:?}");
        }
        // Nobody there: it never went out.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let e = answer(reqwest::Client::new().post(format!("http://{closed}")), Api::Admin(1), true).await;
        assert!(matches!(e, Err(ApiError::Unreachable(_))), "{e:?}");
    }

    /// Plain HTTP only goes to an address on your own network, and only when you allowed it.
    #[test]
    fn cleartext_rules() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let mut not_allowed = draft("http://localhost:9", true);
            not_allowed.allow_http = false;
            assert!(matches!(Synapse::new(not_allowed, secrets()).get(Api::Admin(1), &["server_version"], &[]).await, Err(ApiError::CleartextRefused)));
            let public = draft("http://chat.example.org", true);
            assert!(matches!(Synapse::new(public, secrets()).get(Api::Admin(1), &["server_version"], &[]).await, Err(ApiError::CleartextRefused)));
        });
    }
}
