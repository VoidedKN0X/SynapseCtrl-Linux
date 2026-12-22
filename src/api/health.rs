// SPDX-License-Identifier: GPL-3.0-only
//! Health checks against your server's public face, without any outside tester service (Health.kt):
//!
//! - client discovery (https://<server name>/.well-known/matrix/client) has m.homeserver.base_url, and
//!   that address answers /_matrix/client/versions;
//! - server discovery (…/.well-known/matrix/server) says where other servers reach yours;
//! - federation: that address answers /_matrix/federation/v1/version and /_matrix/key/v2/server with
//!   your server name and a signing key;
//! - large requests: one PUT of about 300 kB, without a token, to the public client address. Synapse
//!   refuses it with a small JSON error before doing anything with it, so nothing changes; a reverse
//!   proxy that can't take large bodies answers with its own error page instead;
//! - MatrixRTC: client discovery lists a LiveKit focus and its service answers /healthz;
//! - LiveKit: the media server next to that service answers its own health check.
//!
//! These are plain public requests over HTTPS, with no token, only to your server name and the hosts
//! its own well-known files name, through a separate HTTP client that never carries the admin token.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::J;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthId {
    Synapse,
    WellKnownClient,
    WellKnownServer,
    Federation,
    LargeRequest,
    Rtc,
    RtcSfu,
}

/// Skip: the check couldn't be made from here (nothing is known to be wrong).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthState {
    Pass,
    Warn,
    Fail,
    Skip,
}

#[derive(Clone, Debug)]
pub struct HealthCheck {
    pub id: HealthId,
    pub state: HealthState,
    pub detail: String,
}

fn check(id: HealthId, state: HealthState, detail: impl Into<String>) -> HealthCheck {
    HealthCheck { id, state, detail: detail.into() }
}

/// The size of the large test request's body.
const BODY_BYTES: usize = 300 * 1024;
/// A passed test is repeated after this long; a forced refresh repeats it at once.
const PASS_MAX_AGE_MS: i64 = 3 * 60 * 60_000;
/// A test that didn't pass is repeated sooner.
const OTHER_MAX_AGE_MS: i64 = 30 * 60_000;
const MAX_BODY: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct LargeResult {
    state: Option<HealthState>,
    detail: String,
    at: i64,
}

/// What the answer to the large test request means: Matrix JSON (whatever the status) got through to
/// Synapse; 413 or 5xx that isn't JSON is the proxy failing; anything else can't be told.
pub fn classify_large(code: u16, json: bool, server: Option<&str>) -> (HealthState, String) {
    let by = server.map(|s| s.trim().chars().take(40).collect::<String>()).filter(|s| !s.is_empty());
    let detail = match by {
        Some(b) => format!("HTTP {code} · {b}"),
        None => format!("HTTP {code}"),
    };
    if json {
        (HealthState::Pass, String::new())
    } else if code == 413 || (500..600).contains(&code) {
        (HealthState::Fail, detail)
    } else {
        (HealthState::Warn, detail)
    }
}

/// Where LiveKit is expected next to the JWT service: …/livekit/jwt → …/livekit/sfu on the same host;
/// the bare host → the root. Anything else: unknown.
pub fn sfu_url(jwt: &url::Url) -> Option<url::Url> {
    let path = jwt.path().trim_end_matches('/').to_string();
    let mut u = jwt.clone();
    u.set_query(None);
    if let Some(prefix) = path.strip_suffix("/jwt").filter(|_| path.ends_with("/livekit/jwt")) {
        u.set_path(&format!("{prefix}/sfu"));
        Some(u)
    } else if path.is_empty() {
        u.set_path("/");
        Some(u)
    } else {
        None
    }
}

/// LiveKit answers GET / with 200 "OK" when ready and 406 "Not Ready…" when not.
pub fn classify_sfu(code: u16, body: &str) -> HealthState {
    if code == 200 && body.trim() == "OK" {
        HealthState::Pass
    } else if code == 406 && body.trim_start().starts_with("Not Ready") {
        HealthState::Fail
    } else if (500..600).contains(&code) {
        HealthState::Warn
    } else {
        HealthState::Skip
    }
}

static LARGE: Mutex<Option<BTreeMap<String, LargeResult>>> = Mutex::new(None);

fn large_path() -> std::path::PathBuf {
    crate::data::prefs::data_dir().join("health").join("large.json")
}

fn large_get(key: &str) -> Option<LargeResult> {
    let mut g = LARGE.lock().ok()?;
    let map = g.get_or_insert_with(|| std::fs::read(large_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    map.get(key).cloned()
}

fn large_put(key: &str, r: LargeResult) {
    let Ok(mut g) = LARGE.lock() else { return };
    let map = g.get_or_insert_with(BTreeMap::new);
    let cutoff = r.at - 7 * 24 * 60 * 60_000;
    map.insert(key.to_string(), r);
    map.retain(|_, v| v.at >= cutoff);
    let p = large_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_vec(&*map) {
        let _ = std::fs::write(p, j);
    }
}

fn fresh(r: &LargeResult, now: i64) -> bool {
    let Some(state) = r.state else { return false };
    let age = now - r.at;
    let max = if state == HealthState::Pass { PASS_MAX_AGE_MS } else { OTHER_MAX_AGE_MS };
    (0..max).contains(&age)
}

struct Fetched {
    code: u16,
    json: Option<Value>,
    text: String,
}

fn client(patient: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .use_preconfigured_tls(crate::api::tls::client_config(None))
        .user_agent(crate::api::USER_AGENT)
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(if patient { 30 } else { 10 }))
        .timeout(Duration::from_secs(if patient { 45 } else { 15 }))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("health client")
}

fn short(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    let mut cur = std::error::Error::source(e);
    while let Some(c) = cur {
        s = c.to_string();
        cur = c.source();
    }
    plain_cause(&s).chars().take(160).collect()
}

/// The system's reason in words for a person: "Network is unreachable (os error 101)" becomes
/// "No network connection"; any other reason only loses its "(os error N)".
pub fn plain_cause(s: &str) -> String {
    let (text, code) = match s.rfind(" (os error ") {
        Some(i) if s.ends_with(')') => (s[..i].trim(), s[i + 11..s.len() - 1].parse::<i32>().ok()),
        _ => (s.trim(), None),
    };
    match code {
        Some(100 | 101) => crate::i18n::t("No network connection").to_string(),
        Some(111) => crate::i18n::t("The server refused the connection").to_string(),
        Some(110 | 112 | 113) => crate::i18n::t("The server didn't answer").to_string(),
        _ => text.to_string(),
    }
}

/// Reads at most 256 kB of the answer; anything bigger reads as empty.
async fn read_capped(r: reqwest::Response) -> String {
    let mut buf: Vec<u8> = vec![];
    let mut stream = r.bytes_stream();
    while let Some(Ok(chunk)) = stream.next().await {
        buf.extend_from_slice(&chunk);
        if buf.len() > MAX_BODY {
            return String::new();
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

async fn fetch(http: &reqwest::Client, url: url::Url) -> Result<Fetched, String> {
    if url.scheme() != "https" {
        return Err("https only".into());
    }
    let r = http.get(url).header("Accept", "application/json").send().await.map_err(|e| short(&e))?;
    let code = r.status().as_u16();
    let text = read_capped(r).await;
    let json = serde_json::from_str::<Value>(&text).ok().filter(|v| v.is_object());
    Ok(Fetched { code, json, text: text.chars().take(200).collect() })
}

async fn large_request(base: &url::Url, server_name: &str) -> HealthCheck {
    let mut url = base.clone();
    {
        let Ok(mut seg) = url.path_segments_mut() else { return check(HealthId::LargeRequest, HealthState::Skip, "") };
        seg.pop_if_empty();
        seg.extend(["_matrix", "client", "v3", "rooms"]);
        seg.push(&format!("!synapsectrl-health-check:{server_name}"));
        seg.extend(["send", "m.room.message", "synapsectrl-health-check"]);
    }
    let body = format!("{{\"msgtype\":\"m.text\",\"body\":\"{}\"}}", "0".repeat(BODY_BYTES));
    match client(true).put(url).header("Accept", "application/json").header("Content-Type", "application/json").body(body).send().await {
        Ok(r) => {
            let code = r.status().as_u16();
            let server = r.headers().get("Server").and_then(|s| s.to_str().ok()).map(str::to_string);
            let text = read_capped(r).await;
            let json = serde_json::from_str::<Value>(&text).ok().is_some_and(|v| v.is_object());
            let (state, detail) = classify_large(code, json, server.as_deref());
            check(HealthId::LargeRequest, state, detail)
        }
        Err(e) => check(HealthId::LargeRequest, HealthState::Warn, short(&e)),
    }
}

/// Runs every check for `server_name`. `synapse_ok` is whether the admin API answered at the saved
/// address (the "Synapse" row). With `force_large` the large test request is sent now; otherwise its
/// last result is used while it's recent enough.
pub async fn check_all(server_name: &str, synapse_ok: bool, synapse_detail: &str, force_large: bool) -> Vec<HealthCheck> {
    let synapse = check(HealthId::Synapse, if synapse_ok { HealthState::Pass } else { HealthState::Fail }, synapse_detail);
    let Ok(base) = url::Url::parse(&format!("https://{server_name}")) else {
        let mut v = vec![synapse];
        v.extend([HealthId::WellKnownClient, HealthId::WellKnownServer, HealthId::Federation, HealthId::Rtc].map(|i| check(i, HealthState::Fail, server_name)));
        return v;
    };
    let http = client(false);
    let mut wk_c = base.clone();
    wk_c.set_path("/.well-known/matrix/client");
    let mut wk_s = base.clone();
    wk_s.set_path("/.well-known/matrix/server");
    let (client_r, server_r) = tokio::join!(fetch(&http, wk_c), fetch(&http, wk_s));

    // --- client discovery
    let client_json = client_r.as_ref().ok().and_then(|f| f.json.clone());
    let base_url = client_json.as_ref().and_then(|j| j.o("m.homeserver").s("base_url")).map(|b| b.trim_end_matches('/').to_string());
    let wk_client = match (&client_r, &client_json, &base_url) {
        (Err(e), _, _) => check(HealthId::WellKnownClient, HealthState::Fail, e.clone()),
        (Ok(f), None, _) => check(HealthId::WellKnownClient, HealthState::Fail, format!("HTTP {}", f.code)),
        (_, _, None) => check(HealthId::WellKnownClient, HealthState::Fail, "m.homeserver.base_url missing"),
        (_, _, Some(b)) => {
            let versions = url::Url::parse(&format!("{b}/_matrix/client/versions")).ok();
            let ok = match versions {
                Some(u) => fetch(&http, u).await.ok().and_then(|f| f.json).is_some_and(|j| j.get("versions").is_some_and(|v| v.is_array())),
                None => false,
            };
            check(HealthId::WellKnownClient, if ok { HealthState::Pass } else { HealthState::Warn }, b.clone())
        }
    };

    // --- large requests through the public address (only when small ones work there)
    let large_fut = async {
        let public = base_url.as_ref().and_then(|b| url::Url::parse(b).ok());
        match (wk_client.state, public) {
            (HealthState::Pass, Some(p)) => {
                let key = p.to_string();
                let now = crate::fmt::now_ms();
                match large_get(&key).filter(|r| !force_large && fresh(r, now)) {
                    Some(r) => Some(check(HealthId::LargeRequest, r.state.unwrap_or(HealthState::Warn), r.detail)),
                    None => {
                        let c = large_request(&p, server_name).await;
                        large_put(&key, LargeResult { state: Some(c.state), detail: c.detail.clone(), at: crate::fmt::now_ms() });
                        Some(c)
                    }
                }
            }
            _ => None,
        }
    };

    // --- server discovery
    let m_server = server_r.ok().and_then(|f| f.json).and_then(|j| j.s("m.server"));
    let wk_server = match &m_server {
        Some(m) => check(HealthId::WellKnownServer, HealthState::Pass, m.clone()),
        None => check(HealthId::WellKnownServer, HealthState::Warn, format!("{server_name}:8448")),
    };

    // --- federation
    let fed_fut = async {
        let target = m_server.clone().unwrap_or_else(|| format!("{server_name}:8448"));
        let Ok(fed) = url::Url::parse(&format!("https://{target}")) else { return check(HealthId::Federation, HealthState::Fail, target) };
        let mut vu = fed.clone();
        vu.set_path("/_matrix/federation/v1/version");
        let mut ku = fed.clone();
        ku.set_path("/_matrix/key/v2/server");
        let (version, keys) = tokio::join!(fetch(&http, vu), fetch(&http, ku));
        let version_ok = version.as_ref().ok().and_then(|f| f.json.as_ref()).is_some_and(|j| j.get("server").is_some_and(|s| s.is_object()));
        let keys_ok = keys.as_ref().ok().and_then(|f| f.json.as_ref()).is_some_and(|j| j.s("server_name").as_deref() == Some(server_name) && j.o("verify_keys").as_object().is_some_and(|m| !m.is_empty()));
        if version_ok && keys_ok {
            check(HealthId::Federation, HealthState::Pass, target)
        } else if version_ok {
            check(HealthId::Federation, HealthState::Warn, format!("{target} · keys"))
        } else {
            match version {
                Err(e) => check(HealthId::Federation, HealthState::Fail, format!("{target} · {e}")),
                Ok(f) => check(HealthId::Federation, HealthState::Fail, format!("{target} · HTTP {}", f.code)),
            }
        }
    };

    // --- MatrixRTC and LiveKit
    let rtc_fut = async {
        let livekit = client_json.as_ref().and_then(|j| j.a("org.matrix.msc4143.rtc_foci").iter().find(|f| f.s("type").as_deref() == Some("livekit")).and_then(|f| f.s("livekit_service_url")));
        let jwt = livekit.as_ref().and_then(|l| url::Url::parse(l).ok());
        let rtc = match (&client_json, &livekit) {
            (None, _) => check(HealthId::Rtc, HealthState::Fail, ""),
            (_, None) => check(HealthId::Rtc, HealthState::Fail, "org.matrix.msc4143.rtc_foci missing"),
            (_, Some(l)) => match &jwt {
                None => check(HealthId::Rtc, HealthState::Fail, l.clone()),
                Some(j) => {
                    let mut h = j.clone();
                    if let Ok(mut seg) = h.path_segments_mut() {
                        seg.pop_if_empty().push("healthz");
                    }
                    match fetch(&http, h).await {
                        Err(e) => check(HealthId::Rtc, HealthState::Fail, format!("{l} · {e}")),
                        Ok(f) if f.code < 500 => check(HealthId::Rtc, HealthState::Pass, l.clone()),
                        Ok(f) => check(HealthId::Rtc, HealthState::Warn, format!("{l} · HTTP {}", f.code)),
                    }
                }
            },
        };
        let sfu = match jwt.as_ref() {
            None => None,
            Some(j) => Some(match sfu_url(j) {
                None => check(HealthId::RtcSfu, HealthState::Skip, ""),
                Some(u) => {
                    let shown = u.to_string().trim_end_matches('/').to_string();
                    match fetch(&http, u).await {
                        Err(e) => check(HealthId::RtcSfu, HealthState::Fail, format!("{shown} · {e}")),
                        Ok(f) => match classify_sfu(f.code, &f.text) {
                            HealthState::Pass => check(HealthId::RtcSfu, HealthState::Pass, shown),
                            HealthState::Skip => check(HealthId::RtcSfu, HealthState::Skip, ""),
                            s => check(HealthId::RtcSfu, s, format!("{shown} · HTTP {}", f.code)),
                        },
                    }
                }
            }),
        };
        (rtc, sfu)
    };

    let (large, federation, (rtc, sfu)) = tokio::join!(large_fut, fed_fut, rtc_fut);
    let mut out = vec![synapse, wk_client, wk_server, federation];
    out.extend(large);
    out.push(rtc);
    out.extend(sfu);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large() {
        assert_eq!(classify_large(401, true, None).0, HealthState::Pass);
        assert_eq!(classify_large(413, false, Some("nginx")), (HealthState::Fail, "HTTP 413 · nginx".into()));
        assert_eq!(classify_large(302, false, None).0, HealthState::Warn);
    }

    #[test]
    fn sfu() {
        let u = url::Url::parse("https://rtc.example.org/livekit/jwt").unwrap();
        assert_eq!(sfu_url(&u).unwrap().as_str(), "https://rtc.example.org/livekit/sfu");
        let u = url::Url::parse("https://lk.example.org").unwrap();
        assert_eq!(sfu_url(&u).unwrap().as_str(), "https://lk.example.org/");
        assert!(sfu_url(&url::Url::parse("https://x.org/other").unwrap()).is_none());
        assert_eq!(classify_sfu(200, "OK\n"), HealthState::Pass);
        assert_eq!(classify_sfu(406, "Not Ready yet"), HealthState::Fail);
    }
}
