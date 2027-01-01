// SPDX-License-Identifier: GPL-3.0-only
//! Every Synapse admin endpoint SynapseCtrl uses (AdminApi.kt, AdminModels.kt), as documented in
//! docs/admin_api/ for Synapse 1.163. Users are listed with v3 and read or changed with v2, devices
//! are v2, room deletion is v2, the rest is v1. Answers are read leniently: a missing or oddly typed
//! field reads as empty, never as a failure. "next_token" is a number for some endpoints and a
//! string for others; both read as text.

use serde_json::{Value, json};

use crate::api::{Api, ApiError, J, Synapse, query};

const V1: Api = Api::Admin(1);
const V2: Api = Api::Admin(2);
const V3: Api = Api::Admin(3);

fn s(v: &Value, k: &str) -> String {
    v.s(k).unwrap_or_default()
}

fn opt(v: &Value, k: &str) -> Option<String> {
    v.s(k).filter(|x| !x.trim().is_empty())
}

fn list<T>(v: &Value, k: &str, f: impl Fn(&Value) -> T) -> Vec<T> {
    v.a(k).iter().map(f).collect()
}

// ---------------------------------------------------------------- users

#[derive(Clone, Debug, Default)]
pub struct Threepid {
    pub medium: String,
    pub address: String,
}

#[derive(Clone, Debug, Default)]
pub struct AdminUser {
    pub name: String,
    pub displayname: Option<String>,
    pub avatar_url: Option<String>,
    pub is_guest: bool,
    pub admin: bool,
    pub user_type: Option<String>,
    pub deactivated: bool,
    pub erased: bool,
    pub shadow_banned: bool,
    pub locked: bool,
    pub suspended: bool,
    pub creation_ts: i64,
    pub last_seen_ts: Option<i64>,
    pub appservice_id: Option<String>,
    pub threepids: Vec<Threepid>,
}

impl AdminUser {
    pub fn from(v: &Value) -> Self {
        Self {
            name: s(v, "name"),
            displayname: opt(v, "displayname"),
            avatar_url: opt(v, "avatar_url"),
            is_guest: v.b("is_guest").or_else(|| v.i("is_guest").map(|i| i != 0)).unwrap_or(false),
            admin: v.b("admin").or_else(|| v.i("admin").map(|i| i != 0)).unwrap_or(false),
            user_type: opt(v, "user_type"),
            deactivated: v.b("deactivated").or_else(|| v.i("deactivated").map(|i| i != 0)).unwrap_or(false),
            erased: v.b("erased").unwrap_or(false),
            shadow_banned: v.b("shadow_banned").or_else(|| v.i("shadow_banned").map(|i| i != 0)).unwrap_or(false),
            locked: v.b("locked").unwrap_or(false),
            suspended: v.b("suspended").unwrap_or(false),
            creation_ts: v.i("creation_ts").unwrap_or(0),
            last_seen_ts: v.i("last_seen_ts").filter(|t| *t > 0),
            appservice_id: opt(v, "appservice_id"),
            threepids: list(v, "threepids", |t| Threepid { medium: s(t, "medium"), address: s(t, "address") }),
        }
    }
    /// The display name, or the user ID without "@" and the server.
    pub fn label(&self) -> String {
        self.displayname.clone().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| localpart(&self.name))
    }
    /// The creation time in milliseconds, whether Synapse sent seconds or milliseconds.
    pub fn created_ms(&self) -> i64 {
        if (1..=99_999_999_999).contains(&self.creation_ts) { self.creation_ts * 1000 } else { self.creation_ts }
    }
}

/// The whole list in Synapse's answer for `user_id`; None when the answer is another's, or lacks the list or a part.
fn threepids_of(v: &Value, user_id: &str) -> Option<Vec<Threepid>> {
    if v.get("name")?.as_str()? != user_id {
        return None;
    }
    let text = |t: &Value, k: &str| t.get(k)?.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    v.get("threepids")?.as_array()?.iter().map(|t| Some(Threepid { medium: text(t, "medium")?, address: text(t, "address")? })).collect()
}

/// @alex:example.org → alex.
pub fn localpart(user_id: &str) -> String {
    let t = user_id.trim_start_matches('@');
    t.split(':').next().unwrap_or(t).to_string()
}

/// A full user ID from what was typed: "alex" or "@alex:example.org", on `server_name`.
pub fn full_user_id(typed: &str, server_name: &str) -> String {
    let t = typed.trim();
    if t.starts_with('@') && t.contains(':') {
        t.to_string()
    } else if t.starts_with('@') {
        format!("{t}:{server_name}")
    } else {
        format!("@{t}:{server_name}")
    }
}

/// Why an ID can't be one of this server's users.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAUser {
    /// No user can have this name.
    Name,
    /// A user of another server.
    Server,
}

/// The same as [full_user_id], if this server can have such a user. Old accounts may have names that
/// can't be made any more: every printable ASCII character but ":" (Matrix spec, historical user IDs).
pub fn local_user_id(typed: &str, server_name: &str) -> Result<String, NotAUser> {
    let id = full_user_id(typed, server_name);
    let (name, server) = id.trim_start_matches('@').split_once(':').ok_or(NotAUser::Name)?;
    if name.is_empty() || id.len() > 255 || id.starts_with("@@") || !name.chars().all(|c| c.is_ascii_graphic()) {
        return Err(NotAUser::Name);
    }
    if server != server_name { Err(NotAUser::Server) } else { Ok(id) }
}

pub struct UserList {
    pub users: Vec<AdminUser>,
    pub next_token: Option<String>,
    pub total: i64,
}

/// Sort orders of the user list (order_by).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserOrder {
    Name,
    DisplayName,
    Created,
    LastSeen,
}

impl UserOrder {
    pub fn param(self) -> &'static str {
        match self {
            UserOrder::Name => "name",
            UserOrder::DisplayName => "displayname",
            UserOrder::Created => "creation_ts",
            UserOrder::LastSeen => "last_seen_ts",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AdminDevice {
    pub device_id: String,
    pub display_name: Option<String>,
    pub last_seen_ip: Option<String>,
    pub last_seen_ts: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct RateLimit {
    pub messages_per_second: Option<i64>,
    pub burst_count: Option<i64>,
}

impl RateLimit {
    pub fn is_set(&self) -> bool {
        self.messages_per_second.is_some() || self.burst_count.is_some()
    }
    /// 0 messages per second: Synapse applies none of its limits to the user, whatever the burst is.
    pub fn is_off(&self) -> bool {
        self.messages_per_second == Some(0)
    }
}

/// What the two fields of the rate limit window mean, next to what the server has now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitEdit {
    /// The same as on the server: nothing to send.
    Unchanged,
    /// Only one of the two: Synapse takes a missing one for 0.
    Half,
    /// A burst of 0 with a limit: Synapse would refuse everything the user sends.
    Blocks,
    /// Not a whole number of 0 or more: (messages right, burst right).
    Wrong(bool, bool),
    /// 0 per second: no limit at all. To be asked first.
    Off,
    Set(i64, i64),
}

pub fn limit_edit(now: &RateLimit, per_second: &str, burst: &str) -> LimitEdit {
    let number = |s: &str| {
        let s = s.trim();
        if s.is_empty() { Ok(None) } else { s.parse::<i64>().ok().filter(|n| *n >= 0).map(Some).ok_or(()) }
    };
    let (m, b) = match (number(per_second), number(burst)) {
        (Ok(m), Ok(b)) => (m, b),
        (m, b) => return LimitEdit::Wrong(m.is_ok(), b.is_ok()),
    };
    match (m, b) {
        _ if (m, b) == (now.messages_per_second, now.burst_count) => LimitEdit::Unchanged,
        (Some(0), _) if now.is_off() => LimitEdit::Unchanged,
        (Some(0), _) => LimitEdit::Off,
        (Some(_), Some(0)) => LimitEdit::Blocks,
        (Some(m), Some(b)) => LimitEdit::Set(m, b),
        _ => LimitEdit::Half,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Connection {
    pub device_id: String,
    pub ip: String,
    pub last_seen: i64,
    pub user_agent: String,
}

#[derive(Clone, Debug, Default)]
pub struct Pusher {
    pub app_display_name: Option<String>,
    pub app_id: String,
    pub url: Option<String>,
    pub device_display_name: Option<String>,
    pub kind: String,
    pub pushkey: String,
}

#[derive(Clone, Debug, Default)]
pub struct RedactStatus {
    /// scheduled, active, complete or failed.
    pub status: String,
    pub failed: Vec<String>,
    pub error: Option<String>,
}

impl RedactStatus {
    pub fn finished(&self) -> bool {
        self.status == "complete" || self.status == "failed"
    }
}

impl Synapse {
    /// GET /_synapse/admin/v3/users. `deactivated` / `admins` / `guests`: Some(true) only those,
    /// Some(false) without them, None both. `name` searches localparts and display names.
    #[allow(clippy::too_many_arguments)]
    pub async fn users(&self, from: Option<String>, limit: i64, name: Option<String>, deactivated: Option<bool>, admins: Option<bool>, guests: Option<bool>, order: UserOrder, backwards: bool) -> Result<UserList, ApiError> {
        let q = query(&[
            ("from", from),
            ("limit", Some(limit.to_string())),
            ("name", name.filter(|n| !n.trim().is_empty())),
            ("deactivated", deactivated.map(|b| b.to_string())),
            ("admins", admins.map(|b| b.to_string())),
            ("guests", guests.map(|b| b.to_string())),
            ("order_by", Some(order.param().into())),
            ("dir", Some(if backwards { "b" } else { "f" }.into())),
        ]);
        let v = self.get(V3, &["users"], &q).await?;
        Ok(UserList { users: list(&v, "users", AdminUser::from), next_token: opt(&v, "next_token"), total: v.i("total").unwrap_or(0) })
    }

    /// GET /_synapse/admin/v2/users/<user_id>.
    pub async fn user(&self, user_id: &str) -> Result<AdminUser, ApiError> {
        Ok(AdminUser::from(&self.get(V2, &["users", user_id], &[]).await?))
    }

    /// The account's e-mail addresses and phone numbers, to send back changed ([Self::set_threepids] replaces them
    /// all). An answer that doesn't clearly hold them is an error: taken for "none", saving would remove the others.
    pub async fn threepids_to_change(&self, user_id: &str) -> Result<Vec<Threepid>, ApiError> {
        threepids_of(&self.get(V2, &["users", user_id], &[]).await?, user_id).ok_or(ApiError::NotSynapse)
    }

    /// PUT /_synapse/admin/v2/users/<user_id>: creates the account (or changes it, if it exists).
    pub async fn create_user(&self, user_id: &str, password: &str, display_name: Option<String>, admin: bool) -> Result<(), ApiError> {
        let mut body = json!({"password": password, "admin": admin});
        if let Some(d) = display_name.filter(|d| !d.trim().is_empty()) {
            body["displayname"] = json!(d);
        }
        self.put(V2, &["users", user_id], Some(body)).await.map(|_| ())
    }

    /// PUT /_synapse/admin/v2/users/<user_id> with only a display name. An empty one removes it.
    pub async fn set_display_name(&self, user_id: &str, name: &str) -> Result<(), ApiError> {
        self.put(V2, &["users", user_id], Some(json!({"displayname": name}))).await.map(|_| ())
    }

    /// POST /_synapse/admin/v1/reset_password/<user_id>.
    pub async fn reset_password(&self, user_id: &str, password: &str, logout_devices: bool) -> Result<(), ApiError> {
        self.post(V1, &["reset_password", user_id], Some(json!({"new_password": password, "logout_devices": logout_devices})), &[]).await.map(|_| ())
    }

    /// PUT /_synapse/admin/v1/users/<user_id>/admin.
    pub async fn set_admin(&self, user_id: &str, admin: bool) -> Result<(), ApiError> {
        self.put(V1, &["users", user_id, "admin"], Some(json!({"admin": admin}))).await.map(|_| ())
    }

    /// POST (ban) or DELETE (unban) /_synapse/admin/v1/users/<user_id>/shadow_ban.
    pub async fn set_shadow_banned(&self, user_id: &str, banned: bool) -> Result<(), ApiError> {
        if banned { self.post(V1, &["users", user_id, "shadow_ban"], None, &[]).await.map(|_| ()) } else { self.delete(V1, &["users", user_id, "shadow_ban"], None).await.map(|_| ()) }
    }

    /// PUT /_synapse/admin/v1/suspend/<user_id>.
    pub async fn set_suspended(&self, user_id: &str, suspended: bool) -> Result<(), ApiError> {
        self.put(V1, &["suspend", user_id], Some(json!({"suspend": suspended}))).await.map(|_| ())
    }

    /// PUT /_synapse/admin/v2/users/<user_id> with "locked".
    pub async fn set_locked(&self, user_id: &str, locked: bool) -> Result<(), ApiError> {
        self.put(V2, &["users", user_id], Some(json!({"locked": locked}))).await.map(|_| ())
    }

    /// POST /_synapse/admin/v1/deactivate/<user_id>. `erase` also removes the profile and marks them erased.
    pub async fn deactivate(&self, user_id: &str, erase: bool) -> Result<(), ApiError> {
        self.post(V1, &["deactivate", user_id], Some(json!({"erase": erase})), &[]).await.map(|_| ())
    }

    /// GET /_synapse/admin/v2/users/<user_id>/devices. Returns the devices and the total.
    pub async fn devices(&self, user_id: &str) -> Result<(Vec<AdminDevice>, i64), ApiError> {
        let v = self.get(V2, &["users", user_id, "devices"], &[]).await?;
        let devs = list(&v, "devices", |d| AdminDevice { device_id: s(d, "device_id"), display_name: opt(d, "display_name"), last_seen_ip: opt(d, "last_seen_ip"), last_seen_ts: d.i("last_seen_ts").filter(|t| *t > 0) });
        let total = v.i("total").unwrap_or(devs.len() as i64);
        Ok((devs, total))
    }

    /// DELETE /_synapse/admin/v2/users/<user_id>/devices/<device_id>: logs that device out.
    pub async fn delete_device(&self, user_id: &str, device_id: &str) -> Result<(), ApiError> {
        self.delete(V2, &["users", user_id, "devices", device_id], None).await.map(|_| ())
    }

    /// POST /_synapse/admin/v2/users/<user_id>/delete_devices.
    pub async fn delete_devices(&self, user_id: &str, ids: Vec<String>) -> Result<(), ApiError> {
        if ids.is_empty() {
            return Ok(());
        }
        self.post(V2, &["users", user_id, "delete_devices"], Some(json!({"devices": ids})), &[]).await.map(|_| ())
    }

    /// GET /_synapse/admin/v1/users/<user_id>/joined_rooms.
    pub async fn joined_rooms(&self, user_id: &str) -> Result<Vec<String>, ApiError> {
        let v = self.get(V1, &["users", user_id, "joined_rooms"], &[]).await?;
        Ok(v.a("joined_rooms").iter().filter_map(|r| r.as_str().map(str::to_string)).collect())
    }

    /// GET /_synapse/admin/v1/users/<user_id>/override_ratelimit: empty when there's no override.
    pub async fn rate_limit(&self, user_id: &str) -> Result<RateLimit, ApiError> {
        let v = self.get(V1, &["users", user_id, "override_ratelimit"], &[]).await?;
        Ok(RateLimit { messages_per_second: v.i("messages_per_second"), burst_count: v.i("burst_count") })
    }

    /// POST /_synapse/admin/v1/users/<user_id>/override_ratelimit. 0 and 0 turns rate limiting off.
    pub async fn set_rate_limit(&self, user_id: &str, mps: i64, burst: i64) -> Result<(), ApiError> {
        self.post(V1, &["users", user_id, "override_ratelimit"], Some(json!({"messages_per_second": mps, "burst_count": burst})), &[]).await.map(|_| ())
    }

    /// DELETE /_synapse/admin/v1/users/<user_id>/override_ratelimit: back to the server's limits.
    pub async fn clear_rate_limit(&self, user_id: &str) -> Result<(), ApiError> {
        self.delete(V1, &["users", user_id, "override_ratelimit"], None).await.map(|_| ())
    }

    /// GET /_synapse/admin/v1/whois/<user_id>, flattened to one row per connection, newest first.
    pub async fn whois(&self, user_id: &str) -> Result<Vec<Connection>, ApiError> {
        let v = self.get(V1, &["whois", user_id], &[]).await?;
        let mut out = vec![];
        if let Some(devs) = v.o("devices").as_object() {
            for (device_id, d) in devs {
                for session in d.a("sessions") {
                    for c in session.a("connections") {
                        out.push(Connection { device_id: device_id.clone(), ip: s(c, "ip"), last_seen: c.i("last_seen").unwrap_or(0), user_agent: s(c, "user_agent") });
                    }
                }
            }
        }
        out.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        Ok(out)
    }

    /// GET /_synapse/admin/v1/users/<user_id>/pushers.
    pub async fn pushers(&self, user_id: &str) -> Result<Vec<Pusher>, ApiError> {
        let v = self.get(V1, &["users", user_id, "pushers"], &[]).await?;
        Ok(list(&v, "pushers", |p| Pusher {
            app_display_name: opt(p, "app_display_name"),
            app_id: s(p, "app_id"),
            url: opt(p.o("data"), "url"),
            device_display_name: opt(p, "device_display_name"),
            kind: s(p, "kind"),
            pushkey: s(p, "pushkey"),
        }))
    }

    /// GET /_synapse/admin/v1/threepid/<medium>/users/<address>: whose e-mail address or phone number
    /// this is. None when no account has it.
    pub async fn find_by_threepid(&self, medium: &str, address: &str) -> Result<Option<String>, ApiError> {
        match self.get(V1, &["threepid", medium, "users", address], &[]).await {
            Ok(v) => Ok(opt(&v, "user_id")),
            Err(ApiError::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// PUT /_synapse/admin/v2/users/<user_id> with "threepids": replaces the account's whole list.
    pub async fn set_threepids(&self, user_id: &str, list: &[Threepid]) -> Result<(), ApiError> {
        let arr: Vec<Value> = list.iter().map(|t| json!({"medium": t.medium, "address": t.address})).collect();
        self.put(V2, &["users", user_id], Some(json!({"threepids": arr}))).await.map(|_| ())
    }

    /// POST /_synapse/admin/v1/user/<user_id>/redact with an empty room list: redacts the user's events
    /// in every room they're in or banned from, at most `limit` per room. Returns the redact ID.
    pub async fn redact_user(&self, user_id: &str, reason: Option<String>, limit: i64) -> Result<String, ApiError> {
        let mut body = json!({"rooms": [], "limit": limit});
        if let Some(r) = reason.filter(|r| !r.trim().is_empty()) {
            body["reason"] = json!(r);
        }
        Ok(s(&self.post(V1, &["user", user_id, "redact"], Some(body), &[]).await?, "redact_id"))
    }

    /// GET /_synapse/admin/v1/user/redact_status/<redact_id>.
    pub async fn redact_status(&self, id: &str) -> Result<RedactStatus, ApiError> {
        let v = self.get(V1, &["user", "redact_status", id], &[]).await?;
        let failed = v.o("failed_redactions").as_object().map(|m| m.values().map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())).collect()).unwrap_or_default();
        Ok(RedactStatus { status: s(&v, "status"), failed, error: opt(&v, "error") })
    }
}

// ---------------------------------------------------------------- media

#[derive(Clone, Debug, Default)]
pub struct LocalMedia {
    pub media_id: String,
    pub media_length: i64,
    pub media_type: Option<String>,
    pub upload_name: Option<String>,
    pub created_ts: i64,
    pub last_access_ts: Option<i64>,
    pub quarantined_by: Option<String>,
}

pub struct MediaList {
    pub media: Vec<LocalMedia>,
    pub next_token: Option<String>,
    pub total: i64,
}

#[derive(Clone, Debug, Default)]
pub struct UserMediaStat {
    pub user_id: String,
    pub displayname: Option<String>,
    pub media_count: i64,
    pub media_length: i64,
}

pub struct MediaStats {
    pub users: Vec<UserMediaStat>,
    pub next_token: Option<String>,
    pub total: i64,
}

fn media_stat(u: &Value) -> UserMediaStat {
    UserMediaStat { user_id: s(u, "user_id"), displayname: opt(u, "displayname"), media_count: u.i("media_count").unwrap_or(0), media_length: u.i("media_length").unwrap_or(0) }
}

impl Synapse {
    /// GET /_synapse/admin/v1/statistics/users/media, biggest users first.
    pub async fn media_stats(&self, from: Option<String>, limit: i64) -> Result<MediaStats, ApiError> {
        let q = query(&[("from", from), ("limit", Some(limit.to_string())), ("order_by", Some("media_length".into())), ("dir", Some("b".into()))]);
        let v = self.get(V1, &["statistics", "users", "media"], &q).await?;
        Ok(MediaStats { users: list(&v, "users", media_stat), next_token: opt(&v, "next_token"), total: v.i("total").unwrap_or(0) })
    }

    /// One user's media usage, from the statistics searched by localpart.
    pub async fn user_media_stat(&self, user_id: &str) -> Result<Option<UserMediaStat>, ApiError> {
        let q = query(&[("search_term", Some(localpart(user_id))), ("limit", Some("100".into()))]);
        let v = self.get(V1, &["statistics", "users", "media"], &q).await?;
        Ok(v.a("users").iter().map(media_stat).find(|u| u.user_id == user_id))
    }

    /// GET /_synapse/admin/v1/users/<user_id>/media, newest first (or biggest first).
    pub async fn user_media(&self, user_id: &str, from: Option<String>, limit: i64, by_size: bool) -> Result<MediaList, ApiError> {
        let q = query(&[("from", from), ("limit", Some(limit.to_string())), ("order_by", Some(if by_size { "media_length" } else { "created_ts" }.into())), ("dir", Some("b".into()))]);
        let v = self.get(V1, &["users", user_id, "media"], &q).await?;
        let media = list(&v, "media", |m| LocalMedia {
            media_id: s(m, "media_id"),
            media_length: m.i("media_length").unwrap_or(0),
            media_type: opt(m, "media_type"),
            upload_name: opt(m, "upload_name"),
            created_ts: m.i("created_ts").unwrap_or(0),
            last_access_ts: m.i("last_access_ts").filter(|t| *t > 0),
            quarantined_by: opt(m, "quarantined_by"),
        });
        Ok(MediaList { media, next_token: opt(&v, "next_token"), total: v.i("total").unwrap_or(0) })
    }

    /// DELETE /_synapse/admin/v1/media/<server_name>/<media_id>.
    pub async fn delete_media(&self, server_name: &str, media_id: &str) -> Result<(), ApiError> {
        self.delete(V1, &["media", server_name, media_id], Some(json!({}))).await.map(|_| ())
    }

    /// POST /_synapse/admin/v1/media/delete?before_ts=…&size_gt=…&keep_profiles=…. Returns how many.
    pub async fn delete_local_media(&self, before_ts: i64, size_gt: i64, keep_profiles: bool) -> Result<i64, ApiError> {
        let q = query(&[("before_ts", Some(before_ts.to_string())), ("size_gt", Some(size_gt.to_string())), ("keep_profiles", Some(keep_profiles.to_string()))]);
        Ok(self.post(V1, &["media", "delete"], None, &q).await?.i("total").unwrap_or(0))
    }

    /// POST /_synapse/admin/v1/purge_media_cache?before_ts=…. Returns how many were deleted.
    pub async fn purge_remote_media(&self, before_ts: i64) -> Result<i64, ApiError> {
        let q = query(&[("before_ts", Some(before_ts.to_string()))]);
        Ok(self.post(V1, &["purge_media_cache"], None, &q).await?.i("deleted").unwrap_or(0))
    }

    /// POST /_synapse/admin/v1/media/quarantine|unquarantine/<server_name>/<media_id>.
    pub async fn set_media_quarantined(&self, server_name: &str, media_id: &str, quarantined: bool) -> Result<(), ApiError> {
        self.post(V1, &["media", if quarantined { "quarantine" } else { "unquarantine" }, server_name, media_id], None, &[]).await.map(|_| ())
    }

    /// POST /_synapse/admin/v1/room/<room_id>/media/quarantine. Returns how many.
    pub async fn quarantine_room_media(&self, room_id: &str) -> Result<i64, ApiError> {
        Ok(self.post(V1, &["room", room_id, "media", "quarantine"], None, &[]).await?.i("num_quarantined").unwrap_or(0))
    }

    /// POST /_synapse/admin/v1/user/<user_id>/media/quarantine. Returns how many.
    pub async fn quarantine_user_media(&self, user_id: &str) -> Result<i64, ApiError> {
        Ok(self.post(V1, &["user", user_id, "media", "quarantine"], None, &[]).await?.i("num_quarantined").unwrap_or(0))
    }
}

// ---------------------------------------------------------------- registration tokens

#[derive(Clone, Debug, Default)]
pub struct RegistrationToken {
    pub token: String,
    /// None: unlimited.
    pub uses_allowed: Option<i64>,
    pub pending: i64,
    pub completed: i64,
    /// Milliseconds; None: never expires.
    pub expiry_time: Option<i64>,
}

impl RegistrationToken {
    fn from(v: &Value) -> Self {
        Self { token: s(v, "token"), uses_allowed: v.i("uses_allowed"), pending: v.i("pending").unwrap_or(0), completed: v.i("completed").unwrap_or(0), expiry_time: v.i("expiry_time") }
    }
    /// Uses left, or None when unlimited.
    pub fn remaining(&self) -> Option<i64> {
        self.uses_allowed.map(|u| (u - self.completed - self.pending).max(0))
    }
    pub fn is_valid(&self, now: i64) -> bool {
        self.expiry_time.is_none_or(|e| e > now) && self.remaining().is_none_or(|r| r > 0)
    }
}

fn null_or<T: serde::Serialize>(v: Option<T>) -> Value {
    v.map(|x| json!(x)).unwrap_or(Value::Null)
}

/// Only what changed: Synapse keeps what isn't named, and refuses an end that has passed, also the token's own.
/// None means unlimited / never expires.
pub fn token_change(old: &RegistrationToken, uses: Option<i64>, expiry: Option<i64>) -> Value {
    let mut body = json!({});
    if uses != old.uses_allowed {
        body["uses_allowed"] = null_or(uses);
    }
    if expiry != old.expiry_time {
        body["expiry_time"] = null_or(expiry);
    }
    body
}

impl Synapse {
    pub async fn registration_tokens(&self) -> Result<Vec<RegistrationToken>, ApiError> {
        let v = self.get(V1, &["registration_tokens"], &[]).await?;
        Ok(list(&v, "registration_tokens", RegistrationToken::from))
    }

    /// POST /_synapse/admin/v1/registration_tokens/new. No token lets Synapse make a random one.
    pub async fn create_registration_token(&self, token: Option<String>, uses: Option<i64>, expiry: Option<i64>) -> Result<RegistrationToken, ApiError> {
        let mut body = json!({"uses_allowed": null_or(uses), "expiry_time": null_or(expiry)});
        match token.filter(|t| !t.trim().is_empty()) {
            Some(t) => body["token"] = json!(t),
            None => body["length"] = json!(16),
        }
        Ok(RegistrationToken::from(&self.post(V1, &["registration_tokens", "new"], Some(body), &[]).await?))
    }

    /// PUT /_synapse/admin/v1/registration_tokens/<token>, with a body of [token_change].
    pub async fn update_registration_token(&self, token: &str, change: Value) -> Result<(), ApiError> {
        self.put(V1, &["registration_tokens", token], Some(change)).await.map(|_| ())
    }

    pub async fn delete_registration_token(&self, token: &str) -> Result<(), ApiError> {
        self.delete(V1, &["registration_tokens", token], None).await.map(|_| ())
    }
}

// ---------------------------------------------------------------- rooms

/// Room IDs with their estimated size, as Synapse lists them (largest first); entries without an
/// ID or with a size that makes no sense are left out.
fn database_rooms_from(v: &Value) -> Vec<(String, i64)> {
    v.get("rooms").and_then(|r| r.as_array()).map(|l| l.iter().filter_map(|e| Some((e.s("room_id").filter(|i| !i.is_empty())?, e.i("estimated_size").filter(|n| *n >= 0)?))).collect()).unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
pub struct AdminRoom {
    /// The estimated size in the database (bytes), when the list came from the database statistics.
    pub db_size: Option<i64>,
    pub room_id: String,
    pub name: Option<String>,
    pub topic: Option<String>,
    pub avatar: Option<String>,
    pub canonical_alias: Option<String>,
    pub joined_members: i64,
    pub joined_local_members: i64,
    pub joined_local_devices: i64,
    pub version: Option<String>,
    pub creator: Option<String>,
    pub encryption: Option<String>,
    pub federatable: bool,
    pub public: bool,
    pub join_rules: Option<String>,
    pub guest_access: Option<String>,
    pub history_visibility: Option<String>,
    pub state_events: i64,
    pub room_type: Option<String>,
    pub tombstoned: bool,
    pub replacement_room: Option<String>,
}

impl AdminRoom {
    pub fn from(v: &Value) -> Self {
        Self {
            db_size: None,
            room_id: s(v, "room_id"),
            name: opt(v, "name"),
            topic: opt(v, "topic"),
            avatar: opt(v, "avatar"),
            canonical_alias: opt(v, "canonical_alias"),
            joined_members: v.i("joined_members").unwrap_or(0),
            joined_local_members: v.i("joined_local_members").unwrap_or(0),
            joined_local_devices: v.i("joined_local_devices").unwrap_or(0),
            version: opt(v, "version"),
            creator: opt(v, "creator"),
            encryption: opt(v, "encryption"),
            federatable: v.b("federatable").unwrap_or(true),
            public: v.b("public").unwrap_or(false),
            join_rules: opt(v, "join_rules"),
            guest_access: opt(v, "guest_access"),
            history_visibility: opt(v, "history_visibility"),
            state_events: v.i("state_events").unwrap_or(0),
            room_type: opt(v, "room_type"),
            tombstoned: v.b("tombstoned").unwrap_or(false),
            replacement_room: opt(v, "replacement_room"),
        }
    }
    pub fn label(&self) -> String {
        self.name.clone().or_else(|| self.canonical_alias.clone()).unwrap_or_else(|| self.room_id.clone())
    }
    pub fn is_space(&self) -> bool {
        self.room_type.as_deref() == Some("m.space")
    }
}

pub struct RoomList {
    pub rooms: Vec<AdminRoom>,
    pub total: i64,
    pub next_batch: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomOrder {
    Name,
    Members,
    LocalMembers,
    State,
}

impl RoomOrder {
    fn param(self) -> &'static str {
        match self {
            RoomOrder::Name => "name",
            RoomOrder::Members => "joined_members",
            RoomOrder::LocalMembers => "joined_local_members",
            RoomOrder::State => "state_events",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeleteStatus {
    pub status: String,
    pub error: Option<String>,
    pub kicked: Vec<String>,
    pub failed_to_kick: Vec<String>,
    pub local_aliases: Vec<String>,
    pub new_room_id: Option<String>,
}


fn strings(v: &Value, k: &str) -> Vec<String> {
    v.a(k).iter().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

impl Synapse {
    /// GET /_synapse/admin/v1/rooms. `public_only` / `empty_only`: Some(true) only those.
    pub async fn rooms(&self, from: Option<String>, limit: i64, search: Option<String>, order: RoomOrder, public_only: Option<bool>, empty_only: Option<bool>) -> Result<RoomList, ApiError> {
        let q = query(&[
            ("from", from),
            ("limit", Some(limit.to_string())),
            ("search_term", search.filter(|s| !s.trim().is_empty())),
            ("order_by", Some(order.param().into())),
            ("dir", Some("f".into())),
            ("public_rooms", public_only.map(|b| b.to_string())),
            ("empty_rooms", empty_only.map(|b| b.to_string())),
        ]);
        let v = self.get(V1, &["rooms"], &q).await?;
        Ok(RoomList { rooms: list(&v, "rooms", AdminRoom::from), total: v.i("total_rooms").unwrap_or(0), next_batch: opt(&v, "next_batch") })
    }

    /// GET /_synapse/admin/v1/statistics/database/rooms: the rooms that take the most space in the
    /// database, largest first, with Synapse's estimate in bytes.
    pub async fn database_rooms(&self) -> Result<Vec<(String, i64)>, ApiError> {
        let v = self.get(V1, &["statistics", "database", "rooms"], &[]).await?;
        Ok(database_rooms_from(&v))
    }

    /// GET /_synapse/admin/v1/rooms/<room_id>/forward_extremities: how many loose ends the room's
    /// history has (more than a few make a room slow).
    pub async fn forward_extremities(&self, room_id: &str) -> Result<i64, ApiError> {
        let v = self.get(V1, &["rooms", room_id, "forward_extremities"], &[]).await?;
        Ok(v.i("count").unwrap_or(0))
    }

    /// DELETE /_synapse/admin/v1/rooms/<room_id>/forward_extremities: how many were removed.
    pub async fn delete_forward_extremities(&self, room_id: &str) -> Result<i64, ApiError> {
        let v = self.delete(V1, &["rooms", room_id, "forward_extremities"], None).await?;
        Ok(v.i("deleted").unwrap_or(0))
    }

    pub async fn room(&self, room_id: &str) -> Result<AdminRoom, ApiError> {
        Ok(AdminRoom::from(&self.get(V1, &["rooms", room_id], &[]).await?))
    }

    pub async fn room_members(&self, room_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(strings(&self.get(V1, &["rooms", room_id, "members"], &[]).await?, "members"))
    }

    /// GET /_synapse/admin/v1/rooms/<room_id>/state: the state events.
    pub async fn room_state(&self, room_id: &str) -> Result<Vec<Value>, ApiError> {
        Ok(self.get(V1, &["rooms", room_id, "state"], &[]).await?.a("state").to_vec())
    }

    /// GET /_synapse/admin/v1/rooms/<room_id>/messages, newest first. Returns the events and "end".
    pub async fn room_messages(&self, room_id: &str, from: Option<String>, limit: i64) -> Result<(Vec<Value>, Option<String>), ApiError> {
        let q = query(&[("from", from), ("limit", Some(limit.to_string())), ("dir", Some("b".into()))]);
        let v = self.get(V1, &["rooms", room_id, "messages"], &q).await?;
        Ok((v.a("chunk").to_vec(), opt(&v, "end")))
    }

    /// POST /_synapse/admin/v1/purge_history/<room_id>. Returns the purge ID.
    pub async fn purge_history(&self, room_id: &str, before_ts: i64, delete_local: bool) -> Result<String, ApiError> {
        Ok(s(&self.post(V1, &["purge_history", room_id], Some(json!({"delete_local_events": delete_local, "purge_up_to_ts": before_ts})), &[]).await?, "purge_id"))
    }

    /// GET /_synapse/admin/v1/purge_history_status/<purge_id>: (status, error).
    pub async fn purge_status(&self, id: &str) -> Result<(String, Option<String>), ApiError> {
        let v = self.get(V1, &["purge_history_status", id], &[]).await?;
        Ok((s(&v, "status"), opt(&v, "error")))
    }

    /// GET /_synapse/admin/v1/rooms/<room_id>/block: (blocked, by whom).
    pub async fn block_status(&self, room_id: &str) -> Result<(bool, Option<String>), ApiError> {
        let v = self.get(V1, &["rooms", room_id, "block"], &[]).await?;
        Ok((v.b("block").unwrap_or(false), opt(&v, "user_id")))
    }

    pub async fn set_blocked(&self, room_id: &str, blocked: bool) -> Result<(), ApiError> {
        self.put(V1, &["rooms", room_id, "block"], Some(json!({"block": blocked}))).await.map(|_| ())
    }

    /// POST /_synapse/admin/v1/rooms/<room_id>/make_room_admin.
    pub async fn make_room_admin(&self, room_id: &str, user_id: &str) -> Result<(), ApiError> {
        self.post(V1, &["rooms", room_id, "make_room_admin"], Some(json!({"user_id": user_id})), &[]).await.map(|_| ())
    }

    /// POST /_matrix/client/v3/rooms/<room_id>/kick: a normal kick by your admin account.
    pub async fn kick(&self, room_id: &str, user_id: &str, reason: Option<String>) -> Result<(), ApiError> {
        let mut body = json!({"user_id": user_id});
        if let Some(r) = reason.filter(|r| !r.trim().is_empty()) {
            body["reason"] = json!(r);
        }
        self.post(Api::Client, &["rooms", room_id, "kick"], Some(body), &[]).await.map(|_| ())
    }

    /// DELETE /_synapse/admin/v2/rooms/<room_id>: starts deleting in the background. Returns the delete ID.
    pub async fn delete_room(&self, room_id: &str, block: bool, purge: bool, new_room_user: Option<String>, room_name: Option<String>, message: Option<String>) -> Result<String, ApiError> {
        let mut body = json!({"block": block, "purge": purge});
        if let Some(u) = new_room_user.filter(|u| !u.is_empty()) {
            body["new_room_user_id"] = json!(u);
            if let Some(n) = room_name.filter(|n| !n.trim().is_empty()) {
                body["room_name"] = json!(n);
            }
            if let Some(m) = message.filter(|m| !m.trim().is_empty()) {
                body["message"] = json!(m);
            }
        }
        Ok(s(&self.delete(V2, &["rooms", room_id], Some(body)).await?, "delete_id"))
    }

    pub async fn delete_status(&self, id: &str) -> Result<DeleteStatus, ApiError> {
        let v = self.get(V2, &["rooms", "delete_status", id], &[]).await?;
        let sr = v.o("shutdown_room");
        Ok(DeleteStatus { status: s(&v, "status"), error: opt(&v, "error"), kicked: strings(sr, "kicked_users"), failed_to_kick: strings(sr, "failed_to_kick_users"), local_aliases: strings(sr, "local_aliases"), new_room_id: opt(sr, "new_room_id") })
    }
}

// ---------------------------------------------------------------- reports

#[derive(Clone, Debug, Default)]
pub struct EventReport {
    pub id: i64,
    pub received_ts: i64,
    pub room_id: String,
    pub name: Option<String>,
    pub event_id: String,
    pub user_id: String,
    pub reason: Option<String>,
    pub score: Option<i64>,
    pub sender: String,
    pub canonical_alias: Option<String>,
    pub event_json: Option<Value>,
}

impl EventReport {
    fn from(v: &Value) -> Self {
        Self {
            id: v.i("id").unwrap_or(0),
            received_ts: v.i("received_ts").unwrap_or(0),
            room_id: s(v, "room_id"),
            name: opt(v, "name"),
            event_id: s(v, "event_id"),
            user_id: s(v, "user_id"),
            reason: opt(v, "reason"),
            score: v.i("score"),
            sender: s(v, "sender"),
            canonical_alias: opt(v, "canonical_alias"),
            event_json: v.get("event_json").filter(|e| e.is_object()).cloned(),
        }
    }
    pub fn room_label(&self) -> String {
        self.name.clone().or_else(|| self.canonical_alias.clone()).unwrap_or_else(|| self.room_id.clone())
    }
}

#[derive(Clone, Debug, Default)]
pub struct UserReport {
    pub id: i64,
    pub received_ts: i64,
    pub target_user_id: String,
    pub user_id: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Destination {
    pub destination: String,
    pub retry_last_ts: i64,
    pub retry_interval: i64,
    pub failure_ts: Option<i64>,
}

impl Destination {
    /// Synapse is backing off from this server right now.
    pub fn failing(&self) -> bool {
        self.failure_ts.is_some() && self.retry_last_ts > 0
    }
}

impl Synapse {
    /// GET /_synapse/admin/v1/event_reports, newest first. Returns (reports, next, total).
    pub async fn event_reports(&self, from: Option<String>, limit: i64) -> Result<(Vec<EventReport>, Option<String>, i64), ApiError> {
        let q = query(&[("from", from), ("limit", Some(limit.to_string())), ("dir", Some("b".into()))]);
        let v = self.get(V1, &["event_reports"], &q).await?;
        Ok((list(&v, "event_reports", EventReport::from), opt(&v, "next_token"), v.i("total").unwrap_or(0)))
    }

    pub async fn event_report(&self, id: i64) -> Result<EventReport, ApiError> {
        Ok(EventReport::from(&self.get(V1, &["event_reports", &id.to_string()], &[]).await?))
    }

    pub async fn delete_event_report(&self, id: i64) -> Result<(), ApiError> {
        self.delete(V1, &["event_reports", &id.to_string()], None).await.map(|_| ())
    }

    pub async fn user_reports(&self, limit: i64) -> Result<Vec<UserReport>, ApiError> {
        let q = query(&[("limit", Some(limit.to_string())), ("dir", Some("b".into()))]);
        let v = self.get(V1, &["user_reports"], &q).await?;
        Ok(list(&v, "user_reports", |r| UserReport { id: r.i("id").unwrap_or(0), received_ts: r.i("received_ts").unwrap_or(0), target_user_id: s(r, "target_user_id"), user_id: s(r, "user_id"), reason: opt(r, "reason") }))
    }

    pub async fn delete_user_report(&self, id: i64) -> Result<(), ApiError> {
        self.delete(V1, &["user_reports", &id.to_string()], None).await.map(|_| ())
    }

    /// GET /_synapse/admin/v1/federation/destinations, the most recently failing first. (list, total)
    pub async fn destinations(&self, limit: i64) -> Result<(Vec<Destination>, i64), ApiError> {
        let q = query(&[("limit", Some(limit.to_string())), ("order_by", Some("failure_ts".into())), ("dir", Some("b".into()))]);
        let v = self.get(V1, &["federation", "destinations"], &q).await?;
        let l = list(&v, "destinations", |d| Destination { destination: s(d, "destination"), retry_last_ts: d.i("retry_last_ts").unwrap_or(0), retry_interval: d.i("retry_interval").unwrap_or(0), failure_ts: d.i("failure_ts") });
        let total = v.i("total").unwrap_or(l.len() as i64);
        Ok((l, total))
    }

    pub async fn reset_connection(&self, destination: &str) -> Result<(), ApiError> {
        self.post(V1, &["federation", "destinations", destination, "reset_connection"], None, &[]).await.map(|_| ())
    }

    /// GET /_synapse/admin/v1/background_updates/status: the names of the updates running.
    pub async fn background_updates(&self) -> Result<Vec<String>, ApiError> {
        let v = self.get(V1, &["background_updates", "status"], &[]).await?;
        Ok(v.o("current_updates").as_object().map(|m| m.values().filter_map(|u| opt(u, "name")).collect()).unwrap_or_default())
    }

    /// POST /_synapse/admin/v1/send_server_notice: needs server notices enabled in homeserver.yaml.
    pub async fn send_server_notice(&self, user_id: &str, text: &str) -> Result<(), ApiError> {
        self.post(V1, &["send_server_notice"], Some(json!({"user_id": user_id, "content": {"msgtype": "m.text", "body": text}})), &[]).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_sent_only_what_changed() {
        let tk = |uses, end| RegistrationToken { token: "abcd".into(), uses_allowed: uses, pending: 0, completed: 1, expiry_time: end };
        let old = tk(Some(3), Some(1_000));
        assert_eq!(token_change(&old, Some(5), Some(1_000)), json!({"uses_allowed": 5}));
        assert_eq!(token_change(&old, None, Some(1_000)), json!({"uses_allowed": null}));
        assert_eq!(token_change(&old, Some(3), Some(9_000)), json!({"expiry_time": 9_000}));
        assert_eq!(token_change(&old, Some(3), None), json!({"expiry_time": null}));
        assert_eq!(token_change(&old, Some(3), Some(1_000)), json!({}));
        assert_eq!(token_change(&tk(None, None), Some(1), Some(9_000)), json!({"uses_allowed": 1, "expiry_time": 9_000}));
    }
    #[test]
    fn rate_limit_window() {
        use LimitEdit::*;
        let none = RateLimit::default();
        let set = |m, b| RateLimit { messages_per_second: Some(m), burst_count: Some(b) };
        // No override: empty fields send nothing, and never 0 by themselves.
        assert_eq!(limit_edit(&none, "", " "), Unchanged);
        assert_eq!(limit_edit(&none, "5", ""), Half);
        assert_eq!(limit_edit(&none, "", "5"), Half);
        assert_eq!(limit_edit(&none, "", "0"), Half);
        assert_eq!(limit_edit(&none, "0", "0"), Off);
        assert_eq!(limit_edit(&none, "0", ""), Off);
        assert_eq!(limit_edit(&none, "0", "7"), Off);
        assert_eq!(limit_edit(&none, "5", "0"), Blocks);
        assert_eq!(limit_edit(&none, " 5", "20 "), Set(5, 20));
        assert_eq!(limit_edit(&none, "1.5", "20"), Wrong(false, true));
        assert_eq!(limit_edit(&none, "", "-1"), Wrong(true, false));
        // With one.
        assert_eq!(limit_edit(&set(5, 20), "5", "20"), Unchanged);
        assert_eq!(limit_edit(&set(5, 20), "5", "30"), Set(5, 30));
        assert_eq!(limit_edit(&set(5, 20), "", ""), Half);
        assert_eq!(limit_edit(&set(5, 20), "0", "20"), Off);
        assert_eq!(limit_edit(&set(0, 0), "0", "9"), Unchanged);
        assert_eq!(limit_edit(&set(0, 0), "5", "9"), Set(5, 9));
        assert!(set(0, 9).is_off() && set(0, 9).is_set() && !none.is_off() && !none.is_set());
    }

    #[test]
    fn who_a_notice_can_go_to() {
        let id = |s| local_user_id(s, "example.org");
        for good in ["alex", "@alex", " @alex:example.org ", "a.b_c=d-e/f+g", "Old~Name!"] {
            assert!(id(good).is_ok(), "{good}");
        }
        assert_eq!(id("alex").unwrap(), "@alex:example.org");
        let long = "a".repeat(250);
        for bad in ["@", "", "alex smith", "@alex smith:example.org", "@:example.org", "@@alex", "josé", &long] {
            assert_eq!(id(bad), Err(NotAUser::Name), "{bad}");
        }
        assert_eq!(id("@alex:example.com"), Err(NotAUser::Server));
        assert_eq!(id("alex:example.org"), Err(NotAUser::Server));
        assert_eq!(local_user_id("alex", "example.org:8448").unwrap(), "@alex:example.org:8448");
        assert!(local_user_id("@alex:example.org", "example.org:8448").is_err());
    }

    #[test]
    fn addresses_are_only_changed_when_all_are_known() {
        let id = "@alex:example.org";
        let mail = json!({"medium": "email", "address": "alex@example.org", "added_at": 1, "validated_at": 1});
        let got = threepids_of(&json!({"name": id, "threepids": [mail, {"medium": "msisdn", "address": "32470000000"}]}), id).unwrap();
        assert_eq!(got.iter().map(|t| t.address.as_str()).collect::<Vec<_>>(), ["alex@example.org", "32470000000"]);
        assert!(threepids_of(&json!({"name": id, "threepids": []}), id).unwrap().is_empty());
        for bad in [
            json!({}),
            json!(null),
            json!([]),
            json!({"name": id}),
            json!({"name": id, "threepids": null}),
            json!({"name": id, "threepids": {}}),
            json!({"threepids": [mail]}),
            json!({"name": "@bo:example.org", "threepids": [mail]}),
            json!({"name": id, "threepids": [mail, {"medium": "email"}]}),
            json!({"name": id, "threepids": [mail, {"medium": "email", "address": ""}]}),
            json!({"name": id, "threepids": [mail, "bo@example.org"]}),
        ] {
            assert!(threepids_of(&bad, id).is_none(), "{bad}");
        }
    }

    /// Synapse's answer for the rooms that take the most space, as its documentation shows it.
    #[test]
    fn database_rooms() {
        let v = json!({"rooms": [
            {"room_id": "!big:example.org", "estimated_size": 47325417353i64},
            {"room_id": "!mid:example.org", "estimated_size": 1048576},
            {"room_id": "", "estimated_size": 5},
            {"room_id": "!odd:example.org"},
            {"room_id": "!neg:example.org", "estimated_size": -1},
            {"estimated_size": 9}
        ]});
        assert_eq!(database_rooms_from(&v), [("!big:example.org".to_string(), 47325417353), ("!mid:example.org".to_string(), 1048576)]);
        assert!(database_rooms_from(&json!({})).is_empty());
        assert!(database_rooms_from(&json!({"rooms": "none"})).is_empty());
    }
}
