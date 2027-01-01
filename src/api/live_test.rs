// SPDX-License-Identifier: GPL-3.0-only
//! Runs every endpoint against a test server (a throwaway Synapse or a mock of its admin API):
//!   SYNAPSE_TEST_URL=https://127.0.0.1:18448 SYNAPSE_TEST_PIN=<sha256> SYNAPSE_TEST_TOKEN=… \
//!   cargo test live -- --ignored --test-threads 1
//! It creates, changes and deletes test data, so never point it at a real server.

use crate::api::admin::{RoomOrder, Threepid, UserOrder};
use crate::api::{ApiError, Synapse};
use crate::data::servers::{Secrets, Server};

fn client() -> Synapse {
    let url = std::env::var("SYNAPSE_TEST_URL").expect("SYNAPSE_TEST_URL");
    let server = Server { url, cert_pin: std::env::var("SYNAPSE_TEST_PIN").unwrap_or_default(), ..Default::default() };
    Synapse::new(server, Some(Secrets { token: std::env::var("SYNAPSE_TEST_TOKEN").unwrap_or_default() }))
}

#[test]
#[ignore]
fn live() {
    crate::rt::rt().block_on(async {
        let c = client();
        let st = c.status().await.expect("status");
        let sn = st.server_name();
        assert!(!st.version.is_empty());
        let users = c.users(None, 10, None, Some(false), None, None, UserOrder::Name, false).await.unwrap();
        assert!(users.total > 0 && users.next_token.is_some());
        let next = c.users(users.next_token.clone(), 10, None, Some(false), None, None, UserOrder::Created, true).await.unwrap();
        assert!(!next.users.is_empty());
        let alex = format!("@alex:{sn}");
        let u = c.user(&alex).await.unwrap();
        assert_eq!(u.name, alex);
        c.set_display_name(&alex, "Alex Test").await.unwrap();
        assert_eq!(c.user(&alex).await.unwrap().displayname.as_deref(), Some("Alex Test"));
        c.set_admin(&alex, true).await.unwrap();
        c.set_admin(&alex, false).await.unwrap();
        c.set_shadow_banned(&alex, true).await.unwrap();
        c.set_shadow_banned(&alex, false).await.unwrap();
        c.set_suspended(&alex, true).await.unwrap();
        c.set_suspended(&alex, false).await.unwrap();
        c.set_locked(&alex, true).await.unwrap();
        c.set_locked(&alex, false).await.unwrap();
        c.reset_password(&alex, "another-password-1", false).await.unwrap();
        let (devs, total) = c.devices(&alex).await.unwrap();
        assert_eq!(devs.len() as i64, total);
        c.delete_device(&alex, &devs[0].device_id).await.unwrap();
        c.delete_devices(&alex, devs.iter().skip(1).map(|d| d.device_id.clone()).collect()).await.unwrap();
        assert_eq!(c.devices(&alex).await.unwrap().0.len(), 0);
        let _ = c.joined_rooms(&alex).await.unwrap();
        c.set_rate_limit(&alex, 0, 0).await.unwrap();
        assert!(c.rate_limit(&alex).await.unwrap().is_set());
        c.clear_rate_limit(&alex).await.unwrap();
        assert!(!c.rate_limit(&alex).await.unwrap().is_set());
        assert!(!c.whois(&alex).await.unwrap().is_empty());
        let _ = c.pushers(&alex).await.unwrap();
        c.set_threepids(&alex, &[Threepid { medium: "email".into(), address: "alex.test@example.org".into() }]).await.unwrap();
        assert_eq!(c.find_by_threepid("email", "alex.test@example.org").await.unwrap().as_deref(), Some(alex.as_str()));
        assert_eq!(c.find_by_threepid("email", "nobody@example.org").await.unwrap(), None);
        let rid = c.redact_user(&alex, Some("test".into()), 1000).await.unwrap();
        assert!(!c.redact_status(&rid).await.unwrap().status.is_empty());
        let new_user = format!("@created-test:{sn}");
        assert!(matches!(c.user(&new_user).await, Err(ApiError::NotFound(_))));
        c.create_user(&new_user, "a-good-password-1", Some("Created".into()), false).await.unwrap();
        c.deactivate(&new_user, true).await.unwrap();
        assert!(c.user(&new_user).await.unwrap().deactivated);

        let stats = c.media_stats(None, 100).await.unwrap();
        let top = stats.users.first().expect("media").user_id.clone();
        let m = c.user_media(&top, None, 50, true).await.unwrap();
        let first = m.media.first().unwrap().media_id.clone();
        c.set_media_quarantined(&sn, &first, true).await.unwrap();
        c.set_media_quarantined(&sn, &first, false).await.unwrap();
        c.delete_media(&sn, &first).await.unwrap();
        // Synapse refuses timestamps from 1970: a year ago keeps today's test media.
        let year_ago = crate::fmt::now_ms() - 365 * 86_400_000;
        let _ = c.delete_local_media(year_ago, 0, true).await.unwrap();
        let _ = c.purge_remote_media(year_ago).await.unwrap();
        let _ = c.quarantine_user_media(&top).await.unwrap();
        let _ = c.user_media_stat(&top).await.unwrap();

        let tk = c.create_registration_token(None, Some(3), None).await.unwrap();
        assert!(!tk.token.is_empty());
        c.update_registration_token(&tk.token, super::admin::token_change(&tk, None, Some(crate::fmt::now_ms() + 86_400_000))).await.unwrap();
        assert!(c.registration_tokens().await.unwrap().iter().any(|t| t.token == tk.token && t.expiry_time.is_some()));
        c.delete_registration_token(&tk.token).await.unwrap();

        let rooms = c.rooms(None, 10, None, RoomOrder::Members, None, None).await.unwrap();
        assert!(rooms.total > 0);
        let room = rooms.rooms.first().unwrap().room_id.clone();
        let _ = c.room(&room).await.unwrap();
        assert!(!c.room_members(&room).await.unwrap().is_empty());
        let _ = c.room_state(&room).await.unwrap();
        let (chunk, end) = c.room_messages(&room, None, 30).await.unwrap();
        assert!(!chunk.is_empty());
        let _ = c.room_messages(&room, end, 30).await.unwrap();
        c.set_blocked(&room, true).await.unwrap();
        assert!(c.block_status(&room).await.unwrap().0);
        c.set_blocked(&room, false).await.unwrap();
        c.make_room_admin(&room, &st.user_id).await.unwrap();
        let _ = c.quarantine_room_media(&room).await.unwrap();
        c.kick(&room, &alex, Some("test".into())).await.unwrap();
        let pid = c.purge_history(&room, crate::fmt::now_ms(), false).await.unwrap();
        let _ = c.purge_status(&pid).await.unwrap();
        let last = rooms.rooms.last().unwrap().room_id.clone();
        let did = c.delete_room(&last, true, true, Some(st.user_id.clone()), Some("Moved".into()), Some("Bye".into())).await.unwrap();
        let _ = c.delete_status(&did).await.unwrap();

        let (reports, _, total) = c.event_reports(None, 50).await.unwrap();
        assert_eq!(reports.len() as i64, total);
        let r = c.event_report(reports[0].id).await.unwrap();
        assert!(r.event_json.is_some());
        c.delete_event_report(r.id).await.unwrap();
        let ur = c.user_reports(100).await.unwrap();
        if let Some(u) = ur.first() {
            c.delete_user_report(u.id).await.unwrap();
        }
        let (dests, _) = c.destinations(100).await.unwrap();
        if let Some(d) = dests.iter().find(|d| d.failing()) {
            c.reset_connection(&d.destination).await.unwrap();
        }
        let _ = c.background_updates().await.unwrap();
        c.send_server_notice(&alex, "Test notice").await.unwrap();
        let s = crate::api::summary::load(&c, false, true, false).await.unwrap();
        assert!(s.users_total.is_some() && s.media.is_some());
    });
}

/// Read-only mode refuses every change before anything is sent.
#[test]
#[ignore]
fn live_read_only() {
    crate::rt::rt().block_on(async {
        let url = std::env::var("SYNAPSE_TEST_URL").expect("SYNAPSE_TEST_URL");
        let server = Server { url, cert_pin: std::env::var("SYNAPSE_TEST_PIN").unwrap_or_default(), read_only: true, ..Default::default() };
        let c = Synapse::new(server, Some(Secrets { token: std::env::var("SYNAPSE_TEST_TOKEN").unwrap_or_default() }));
        assert!(c.status().await.is_ok());
        assert!(matches!(c.set_admin("@x:y", true).await, Err(ApiError::ReadOnly)));
    });
}
