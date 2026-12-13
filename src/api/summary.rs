// SPDX-License-Identifier: GPL-3.0-only
//! What the Overview shows and the background checks read (Summary.kt, OverviewRepository.kt): user
//! counts, rooms, open event reports, local media usage, failing federation destinations, background
//! updates and the health checks, all with reads only.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::api::admin::UserOrder;
use crate::api::health::{self, HealthCheck, HealthState};
use crate::api::{ApiError, ServerStatus, Synapse};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Critical,
    Warning,
    Info,
}

/// Local media usage, added up over the users' media statistics. `partial`: there were more users
/// with media than SynapseCtrl added up.
#[derive(Clone, Copy, Debug)]
pub struct MediaTotals {
    pub bytes: i64,
    pub count: i64,
    pub partial: bool,
    pub loaded_at: i64,
}

/// The numbers on the Overview. None means that part couldn't be loaded.
#[derive(Clone, Debug)]
pub struct Summary {
    pub status: ServerStatus,
    pub users_total: Option<i64>,
    pub users_active: Option<i64>,
    pub users_deactivated: Option<i64>,
    pub rooms: Option<i64>,
    pub media: Option<MediaTotals>,
    pub reports_total: Option<i64>,
    pub failing_destinations: Vec<String>,
    pub background: Vec<String>,
    pub health: Vec<HealthCheck>,
    pub loaded_at: i64,
}

impl Summary {
    pub fn failing_health(&self) -> Vec<HealthCheck> {
        self.health.iter().filter(|h| h.state == HealthState::Fail).cloned().collect()
    }
    /// The homeserver host from client discovery, when the health check found one.
    pub fn homeserver_host(&self) -> Option<String> {
        self.health.iter().find(|h| h.id == health::HealthId::WellKnownClient).and_then(|h| url::Url::parse(&h.detail).ok()).and_then(|u| u.host_str().map(str::to_string))
    }
}

/// Something on the Overview that needs a look, most important first.
#[derive(Clone, Debug)]
pub enum Attention {
    HealthFailing(Vec<HealthCheck>),
    Reports(i64),
    FederationFailing(Vec<String>),
    MediaOver(i64, i64),
    BackgroundRunning(Vec<String>),
}

impl Attention {
    pub fn severity(&self) -> Severity {
        match self {
            Attention::HealthFailing(_) => Severity::Critical,
            Attention::Reports(_) | Attention::FederationFailing(_) | Attention::MediaOver(..) => Severity::Warning,
            Attention::BackgroundRunning(_) => Severity::Info,
        }
    }
    pub fn of(s: &Summary, media_threshold: i64) -> Vec<Attention> {
        let mut v = vec![];
        let failing = s.failing_health();
        if !failing.is_empty() {
            v.push(Attention::HealthFailing(failing));
        }
        if let Some(r) = s.reports_total.filter(|r| *r > 0) {
            v.push(Attention::Reports(r));
        }
        if !s.failing_destinations.is_empty() {
            v.push(Attention::FederationFailing(s.failing_destinations.clone()));
        }
        if let Some(m) = s.media.filter(|m| media_threshold > 0 && m.bytes >= media_threshold) {
            v.push(Attention::MediaOver(m.bytes, media_threshold));
        }
        if !s.background.is_empty() {
            v.push(Attention::BackgroundRunning(s.background.clone()));
        }
        v.sort_by_key(|a| a.severity());
        v
    }
}

// ---------------------------------------------------------------- media totals cache

/// A total younger than this is shared by the Overview and the background checks.
const MEDIA_MAX_AGE_MS: i64 = 10 * 60_000;
static MEDIA: Mutex<Option<HashMap<String, MediaTotals>>> = Mutex::new(None);

pub fn media_key(c: &Synapse) -> String {
    format!("{}|{}", c.server().id, c.server().url)
}

pub fn media_fresh(key: &str) -> Option<MediaTotals> {
    let now = crate::fmt::now_ms();
    MEDIA.lock().ok()?.as_ref()?.get(key).copied().filter(|m| (0..MEDIA_MAX_AGE_MS).contains(&(now - m.loaded_at)))
}

pub fn media_last(key: &str) -> Option<MediaTotals> {
    MEDIA.lock().ok()?.as_ref()?.get(key).copied()
}

fn media_put(key: &str, m: MediaTotals) {
    if let Ok(mut g) = MEDIA.lock() {
        g.get_or_insert_with(HashMap::new).insert(key.to_string(), m);
    }
}

/// Drops what's kept for the server (it was removed, or media was just deleted on it).
pub fn media_forget(server_id: &str) {
    if let Ok(mut g) = MEDIA.lock() {
        if let Some(m) = g.as_mut() {
            m.retain(|k, _| !k.starts_with(&format!("{server_id}|")));
        }
    }
}

/// Adds up the users' media statistics, biggest users first: pages of 100, at most 20 pages.
pub async fn load_media_totals(c: &Synapse) -> Option<MediaTotals> {
    let (mut bytes, mut count, mut from, mut pages) = (0i64, 0i64, None, 0);
    loop {
        let page = c.media_stats(from.clone(), 100).await.ok()?;
        for u in &page.users {
            bytes += u.media_length;
            count += u.media_count;
        }
        from = page.next_token;
        pages += 1;
        if from.is_none() || pages >= 20 {
            break;
        }
    }
    let m = MediaTotals { bytes, count, partial: from.is_some(), loaded_at: crate::fmt::now_ms() };
    media_put(&media_key(c), m);
    Some(m)
}

/// Loads everything the Overview shows. Each part is loaded on its own, so one failing part doesn't
/// hide the rest; who's signed in and admin access must work, or the whole summary fails.
/// `include_media`: add up media usage (or take a fresh cached total). `health`: run the health
/// checks (`force_large` sends the large test now).
pub async fn load(c: &Synapse, health: bool, include_media: bool, force_large: bool) -> Result<Summary, ApiError> {
    let status = c.status().await?;
    let server_name = status.server_name();
    let active = async { c.users(None, 1, None, Some(false), None, None, UserOrder::Name, false).await.ok().map(|l| l.total) };
    let deactivated = async { c.users(None, 1, None, Some(true), None, None, UserOrder::Name, false).await.ok().map(|l| l.total) };
    let rooms = async { c.rooms(None, 1, None, crate::api::admin::RoomOrder::Name, None, None).await.ok().map(|r| r.total) };
    let reports = async { c.event_reports(None, 1).await.ok().map(|r| r.2) };
    let media = async {
        if !include_media {
            return None;
        }
        match media_fresh(&media_key(c)) {
            Some(m) => Some(m),
            None => load_media_totals(c).await,
        }
    };
    let failing = async { c.destinations(100).await.map(|(l, _)| l.into_iter().filter(|d| d.failing()).map(|d| d.destination).collect()).unwrap_or_default() };
    let background = async { c.background_updates().await.unwrap_or_default() };
    let checks = async {
        if !health || server_name.is_empty() {
            vec![]
        } else {
            health::check_all(&server_name, true, &c.server().display_url(), force_large).await
        }
    };
    let (users_active, users_deactivated, rooms, reports_total, media, failing_destinations, background, health) = tokio::join!(active, deactivated, rooms, reports, media, failing, background, checks);
    let users_total = match (users_active, users_deactivated) {
        (Some(a), Some(d)) => Some(a + d),
        _ => None,
    };
    Ok(Summary { status, users_total, users_active, users_deactivated, rooms, media, reports_total, failing_destinations, background, health, loaded_at: crate::fmt::now_ms() })
}

/// The newest `n` users, newest first (for the new-users notification).
pub async fn newest_users(c: &Synapse, n: i64) -> Vec<String> {
    c.users(None, n.clamp(1, 5), None, None, None, None, UserOrder::Created, true).await.map(|l| l.users.into_iter().map(|u| u.name).collect()).unwrap_or_default()
}
