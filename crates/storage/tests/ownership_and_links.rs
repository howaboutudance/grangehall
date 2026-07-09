// SPDX-License-Identifier: AGPL-3.0-only

//! Ownership-contract and link integration tests: re-syncs never clobber
//! adopted events (PRD §6.3, acceptance §5.7), and ticket links obey
//! exactly-one-owner with validated reordering.

use domain::{EventOwnership, EventStatus, LinkKind, LinkOwner, SourceId};
use sqlx::PgPool;
use storage::{
    CalendarSourceRepo, EventRepo, LinkRepo, LinkUpdate, NewLink, NewMirrorEvent, StorageError,
    SyncBookkeeping,
};

mod util;
use util::{new_event, t};

async fn mirror_fixture(conn: &mut sqlx::PgConnection) -> (SourceId, domain::Event) {
    let source = CalendarSourceRepo::create(conn, "venue feed", "https://example.org/cal.ics")
        .await
        .unwrap();
    let mirror = EventRepo::create_mirror(
        conn,
        &NewMirrorEvent {
            source_id: source.id,
            ical_uid: "uid-1@example.org".into(),
            ical_sequence: Some(0),
            raw_ical: Some("BEGIN:VEVENT...".into()),
            status: EventStatus::Scheduled,
            event: new_event("jazz night", t("2026-09-01T02:00:00Z")),
        },
    )
    .await
    .unwrap();
    (source.id, mirror)
}

#[sqlx::test]
async fn resync_updates_mirror_but_never_adopted(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let (source_id, mirror) = mirror_fixture(&mut conn).await;

    // While a mirror: the sync update applies.
    let mut up_event = storage::EventUpdate {
        title: "jazz night (renamed)".into(),
        description: String::new(),
        timezone: "America/Los_Angeles".into(),
        dtstart: mirror.dtstart,
        dtend: mirror.dtend,
        recurrence: None,
        location: domain::Location::default(),
        federate: true,
    };
    let updated = EventRepo::update_mirror(
        &mut conn,
        source_id,
        "uid-1@example.org",
        &storage::MirrorUpdate {
            ical_sequence: Some(1),
            raw_ical: None,
            status: EventStatus::Scheduled,
            event: up_event.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.unwrap().title, "jazz night (renamed)");

    // Adopt it (PRD §6.3): ownership mirror → owned.
    let adopted = EventRepo::adopt(&mut conn, mirror.id).await.unwrap();
    assert_eq!(adopted.ownership, EventOwnership::Owned);

    // A later re-sync with a higher sequence must NOT touch it.
    up_event.title = "clobbered by feed".into();
    let clobber = EventRepo::update_mirror(
        &mut conn,
        source_id,
        "uid-1@example.org",
        &storage::MirrorUpdate {
            ical_sequence: Some(2),
            raw_ical: None,
            status: EventStatus::Scheduled,
            event: up_event,
        },
    )
    .await
    .unwrap();
    assert!(clobber.is_none(), "adopted events are never sync-updated");
    let after = EventRepo::get(&mut conn, mirror.id).await.unwrap();
    assert_eq!(after.title, "jazz night (renamed)");

    // A vanished UID cancels mirrors, not adopted events.
    let cancel = EventRepo::cancel_mirror(&mut conn, source_id, "uid-1@example.org")
        .await
        .unwrap();
    assert!(cancel.is_none());
    assert_eq!(
        EventRepo::get(&mut conn, mirror.id).await.unwrap().status,
        EventStatus::Scheduled
    );
}

#[sqlx::test]
async fn adopt_is_mirror_only(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let local = EventRepo::create(&mut conn, &new_event("local", t("2026-08-05T01:00:00Z")))
        .await
        .unwrap();
    assert!(matches!(
        EventRepo::adopt(&mut conn, local.id).await,
        Err(StorageError::InvalidState(_))
    ));

    let (_, mirror) = mirror_fixture(&mut conn).await;
    EventRepo::adopt(&mut conn, mirror.id).await.unwrap();
    // A second adopt is InvalidState (already owned).
    assert!(matches!(
        EventRepo::adopt(&mut conn, mirror.id).await,
        Err(StorageError::InvalidState(_))
    ));
}

#[sqlx::test]
async fn removing_a_source_keeps_adopted_events(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let (source_id, mirror) = mirror_fixture(&mut conn).await;
    let second = EventRepo::create_mirror(
        &mut conn,
        &NewMirrorEvent {
            source_id,
            ical_uid: "uid-2@example.org".into(),
            ical_sequence: Some(0),
            raw_ical: None,
            status: EventStatus::Scheduled,
            event: new_event("still a mirror", t("2026-09-08T02:00:00Z")),
        },
    )
    .await
    .unwrap();

    EventRepo::adopt(&mut conn, mirror.id).await.unwrap();

    let removed = CalendarSourceRepo::delete_mirrors(&mut conn, source_id)
        .await
        .unwrap();
    assert_eq!(removed, 1);
    CalendarSourceRepo::delete(&mut conn, source_id)
        .await
        .unwrap();

    // The adopted event survives, detached from the (gone) source.
    let survivor = EventRepo::get(&mut conn, mirror.id).await.unwrap();
    assert_eq!(survivor.calendar_source_id, None);
    assert!(matches!(
        EventRepo::get(&mut conn, second.id).await,
        Err(StorageError::NotFound)
    ));
}

#[sqlx::test]
async fn sync_bookkeeping_round_trip(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let source = CalendarSourceRepo::create(&mut conn, "s", "https://example.org/c.ics")
        .await
        .unwrap();
    assert_eq!(source.sync_status, domain::SyncStatus::Never);

    let ok = CalendarSourceRepo::record_sync(
        &mut conn,
        source.id,
        &SyncBookkeeping::Ok {
            etag: Some("\"abc\"".into()),
            last_modified: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(ok.sync_status, domain::SyncStatus::Ok);
    assert_eq!(ok.etag.as_deref(), Some("\"abc\""));
    assert!(ok.last_synced_at.is_some());
    assert_eq!(ok.last_error, None);

    let err = CalendarSourceRepo::record_sync(
        &mut conn,
        source.id,
        &SyncBookkeeping::Error {
            message: "HTTP 503".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(err.sync_status, domain::SyncStatus::Error);
    assert_eq!(err.last_error.as_deref(), Some("HTTP 503"));
    // Validators survive a failed sync.
    assert_eq!(err.etag.as_deref(), Some("\"abc\""));
}

#[sqlx::test]
async fn links_owner_scoping_and_reorder(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let event = EventRepo::create(&mut conn, &new_event("show", t("2026-08-10T02:00:00Z")))
        .await
        .unwrap();
    let owner = LinkOwner::Event(event.id);

    let l1 = LinkRepo::create(
        &mut conn,
        &NewLink {
            owner,
            kind: LinkKind::Presale,
            label: "presale".into(),
            url: "https://tickets.example.org/1".into(),
        },
    )
    .await
    .unwrap();
    let l2 = LinkRepo::create(
        &mut conn,
        &NewLink {
            owner,
            kind: LinkKind::Album,
            label: "album".into(),
            url: "https://photos.example.org".into(),
        },
    )
    .await
    .unwrap();
    assert!(l1.position < l2.position);

    // Reorder must name exactly the owner's link set.
    assert!(matches!(
        LinkRepo::reorder(&mut conn, owner, &[l1.id]).await,
        Err(StorageError::InvalidState(_))
    ));
    let reordered = LinkRepo::reorder(&mut conn, owner, &[l2.id, l1.id])
        .await
        .unwrap();
    assert_eq!(reordered[0].id, l2.id);
    assert_eq!(reordered[1].id, l1.id);
    assert!(reordered[0].position < reordered[1].position);

    let updated = LinkRepo::update(
        &mut conn,
        l1.id,
        &LinkUpdate {
            kind: LinkKind::Door,
            label: "door tickets".into(),
            url: "https://tickets.example.org/door".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.kind, LinkKind::Door);

    LinkRepo::delete(&mut conn, l2.id).await.unwrap();
    let remaining = LinkRepo::list_for_owner(&mut conn, owner).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, l1.id);
}
