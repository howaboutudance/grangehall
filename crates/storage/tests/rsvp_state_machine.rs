// SPDX-License-Identifier: AGPL-3.0-only

//! RSVP state-machine integration tests (DESIGN §6.2, acceptance §5.4):
//! pending RSVPs never appear in any public count, confirmation moves
//! them in, timed-out pending rows are purged, and magic links are
//! single-use with only hashes at rest.

use chrono::{Duration, Utc};
use domain::{MagicLinkPurpose, RsvpStatus};
use sqlx::PgPool;
use storage::{AttendeeRepo, MagicLinkRepo, NewAttendee, StorageError};

mod util;
use util::single_instance;

fn rsvp(instance: domain::InstanceId, alias: &str, email: &str) -> NewAttendee {
    NewAttendee {
        instance_id: instance,
        alias: alias.into(),
        email: email.into(),
        phone: None,
        status: RsvpStatus::Going,
        email_notifications_opt_in: false,
        sms_notifications_opt_in: false,
    }
}

#[sqlx::test]
async fn pending_never_in_public_counts_confirm_moves_it(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;

    let att = AttendeeRepo::create(&mut conn, &rsvp(instance, "dana", "dana@example.org"))
        .await
        .unwrap();
    assert_eq!(att.state, domain::RsvpState::Pending);

    // Pending: publicly invisible, zero headcount.
    let (attendees, counts) = AttendeeRepo::public_attendance(&mut conn, instance)
        .await
        .unwrap();
    assert!(attendees.is_empty());
    assert_eq!(counts.going, 0);

    // Confirmed: visible as alias only, counted once.
    let confirmed = AttendeeRepo::confirm(&mut conn, att.id).await.unwrap();
    assert_eq!(confirmed.state, domain::RsvpState::Confirmed);
    assert!(confirmed.confirmed_at.is_some());

    let (attendees, counts) = AttendeeRepo::public_attendance(&mut conn, instance)
        .await
        .unwrap();
    assert_eq!(attendees.len(), 1);
    assert_eq!(attendees[0].alias, "dana");
    assert_eq!(counts.going, 1);
}

#[sqlx::test]
async fn flood_of_pending_rows_leaves_headcount_unmoved(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;

    for i in 0..50 {
        AttendeeRepo::create(
            &mut conn,
            &rsvp(instance, &format!("bot{i}"), &format!("bot{i}@example.org")),
        )
        .await
        .unwrap();
    }
    let (attendees, counts) = AttendeeRepo::public_attendance(&mut conn, instance)
        .await
        .unwrap();
    assert!(attendees.is_empty(), "a flood must not move public counts");
    assert_eq!(counts.going + counts.maybe + counts.waitlisted, 0);

    // The flood is purgeable; confirmed rows survive the purge.
    let real = AttendeeRepo::create(&mut conn, &rsvp(instance, "real", "real@example.org"))
        .await
        .unwrap();
    AttendeeRepo::confirm(&mut conn, real.id).await.unwrap();

    let purged = AttendeeRepo::purge_expired_pending(
        &mut conn,
        Utc::now() + Duration::hours(49),
        Duration::hours(48),
    )
    .await
    .unwrap();
    assert_eq!(purged, 50);
    let survivors = AttendeeRepo::list_contacts(&mut conn, instance)
        .await
        .unwrap();
    assert_eq!(survivors.len(), 1);
    assert_eq!(survivors[0].alias, "real");
}

#[sqlx::test]
async fn purge_spares_fresh_pending_rows(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    AttendeeRepo::create(&mut conn, &rsvp(instance, "fresh", "fresh@example.org"))
        .await
        .unwrap();

    let purged = AttendeeRepo::purge_expired_pending(&mut conn, Utc::now(), Duration::hours(48))
        .await
        .unwrap();
    assert_eq!(purged, 0);
}

#[sqlx::test]
async fn magic_links_hashed_at_rest_and_single_use(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(&mut conn, &rsvp(instance, "kim", "kim@example.org"))
        .await
        .unwrap();

    let token = MagicLinkRepo::issue(
        &mut conn,
        att.id,
        MagicLinkPurpose::ConfirmEmail,
        Duration::hours(48),
    )
    .await
    .unwrap();

    // Only the hash is at rest: the plaintext token appears nowhere in the
    // table.
    let stored: Vec<Vec<u8>> = sqlx::query_scalar!("SELECT token_hash FROM magic_links")
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0], token.as_bytes());

    // Wrong purpose does not resolve.
    assert!(matches!(
        MagicLinkRepo::lookup(&mut conn, &token, MagicLinkPurpose::EditRsvp).await,
        Err(StorageError::NotFound)
    ));

    // Lookup does not consume; consume works exactly once.
    MagicLinkRepo::lookup(&mut conn, &token, MagicLinkPurpose::ConfirmEmail)
        .await
        .unwrap();
    let link = MagicLinkRepo::consume(&mut conn, &token, MagicLinkPurpose::ConfirmEmail)
        .await
        .unwrap();
    assert_eq!(link.attendee_id, att.id);
    assert!(matches!(
        MagicLinkRepo::consume(&mut conn, &token, MagicLinkPurpose::ConfirmEmail).await,
        Err(StorageError::NotFound)
    ));
}

#[sqlx::test]
async fn expired_magic_link_is_unusable(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(&mut conn, &rsvp(instance, "eve", "eve@example.org"))
        .await
        .unwrap();
    let token = MagicLinkRepo::issue(
        &mut conn,
        att.id,
        MagicLinkPurpose::EditRsvp,
        Duration::zero(),
    )
    .await
    .unwrap();
    assert!(matches!(
        MagicLinkRepo::consume(&mut conn, &token, MagicLinkPurpose::EditRsvp).await,
        Err(StorageError::NotFound)
    ));
}

#[sqlx::test]
async fn self_update_and_cancel(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(
        &mut conn,
        &NewAttendee {
            phone: Some("+15550100".into()),
            ..rsvp(instance, "lee", "lee@example.org")
        },
    )
    .await
    .unwrap();

    let updated = AttendeeRepo::self_update(
        &mut conn,
        att.id,
        &storage::SelfUpdate {
            alias: Some("leigh".into()),
            status: Some(RsvpStatus::Maybe),
            phone: Some(None), // clear it
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.alias, "leigh");
    assert_eq!(updated.status, RsvpStatus::Maybe);
    assert_eq!(updated.phone, None);
    // Untouched fields survive.
    assert_eq!(updated.email, "lee@example.org");

    AttendeeRepo::delete(&mut conn, att.id).await.unwrap();
    assert!(matches!(
        AttendeeRepo::get(&mut conn, att.id).await,
        Err(StorageError::NotFound)
    ));
}

/// The organizer contact path returns contact fields; the public path's
/// return type has none (the type-level guarantee is compile-time; this
/// asserts the row-level filtering).
#[sqlx::test]
async fn contact_path_vs_public_path(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(&mut conn, &rsvp(instance, "sam", "sam@example.org"))
        .await
        .unwrap();
    AttendeeRepo::confirm(&mut conn, att.id).await.unwrap();

    let contacts = AttendeeRepo::list_contacts(&mut conn, instance)
        .await
        .unwrap();
    assert_eq!(contacts[0].email, "sam@example.org");

    let (public, _) = AttendeeRepo::public_attendance(&mut conn, instance)
        .await
        .unwrap();
    // PublicAttendee has exactly alias + status; this line is the
    // compile-time witness that no contact field exists to leak.
    let domain::PublicAttendee { alias, status } = &public[0];
    assert_eq!(alias, "sam");
    assert_eq!(*status, RsvpStatus::Going);
}
