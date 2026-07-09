// SPDX-License-Identifier: AGPL-3.0-only

//! Stage C integration tests against real Postgres (IMPLEMENTATION_PLAN
//! §4): transactional enqueue (acceptance §5.9), regeneration preserving
//! detached overrides and their RSVPs (§5.3), auth gating on every
//! private service (§5.5/§5.6), login and RSVP rate limits, the RSVP
//! confirm flow, and ingest/re-sync/adopt survival through the full sync
//! path (§5.7).

use std::sync::Arc;
use std::time::Duration as StdDuration;

use async_trait::async_trait;
use calsource::{CalendarFeedSource, FetchOutcome};
use chrono::{DateTime, Duration, Utc};
use domain::{EventId, FeedWindow, InstanceId, MagicLinkPurpose, RsvpStatus, SourceId};
use sqlx::PgPool;
use tonic::{Code, Request};

use server::grpc::auth_svc::AuthSvc;
use server::grpc::events_svc::EventsSvc;
use server::grpc::rsvp_svc::RsvpSvc;
use server::jobs::{self, EmailInput};
use server::proto::events::v1 as pb;
use server::proto::events::v1::auth_service_server::AuthService;
use server::proto::events::v1::event_service_server::EventService;
use server::proto::events::v1::rsvp_service_server::RsvpService;
use server::ratelimit::RateLimiter;
use server::regen::regenerate_event;
use server::state::AppState;
use server::sync::sync_source;
use storage::{AttendeeRepo, EventRepo, InstanceRepo, MagicLinkRepo, NewAttendee};

fn t(rfc3339: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .with_timezone(&Utc)
}

async fn app_state(pool: PgPool) -> AppState {
    underway::run_migrations(&pool).await.unwrap();
    let cfg = Arc::new(server::config::Config {
        database_url: String::new(),
        bind_addr: String::new(),
        base_url: "http://localhost:8080".into(),
        admin_username: None,
        admin_password: None,
        feed_window: FeedWindow::new(6),
        frontend_dist: None,
        attachments_dir: String::new(),
    });
    let jobs = Arc::new(
        jobs::build(
            pool.clone(),
            Arc::new(notify::ConsoleMailer),
            cfg.base_url.clone(),
            cfg.feed_window,
        )
        .await
        .unwrap(),
    );
    let dir = tempfile::tempdir().unwrap();
    AppState {
        db: pool,
        cfg,
        store: Arc::new(attachments::LocalFsStore::new(dir.keep())),
        jobs,
        fetcher: Arc::new(calsource::IcalSubscriptionSource::new()),
        login_limiter: Arc::new(RateLimiter::new(10, StdDuration::from_secs(300))),
        rsvp_limiter: Arc::new(RateLimiter::new(20, StdDuration::from_secs(60))),
    }
}

/// A metadata map carrying a valid session cookie.
async fn login_metadata(state: &AppState) -> tonic::metadata::MetadataMap {
    let mut conn = state.db.acquire().await.unwrap();
    let token = storage::SessionRepo::create(&mut conn, Duration::hours(1))
        .await
        .unwrap();
    let mut metadata = tonic::metadata::MetadataMap::new();
    metadata.insert(
        "cookie",
        format!("grangehall_session={token}").parse().unwrap(),
    );
    metadata
}

fn with_metadata<T>(metadata: &tonic::metadata::MetadataMap, message: T) -> Request<T> {
    let mut req = Request::new(message);
    *req.metadata_mut() = metadata.clone();
    req
}

async fn weekly_event(state: &AppState) -> domain::Event {
    let mut conn = state.db.acquire().await.unwrap();
    let start = t("2026-08-04T19:00:00Z"); // a Tuesday
    let event = EventRepo::create(
        &mut conn,
        &storage::NewEvent {
            title: "weekly session".into(),
            description: String::new(),
            timezone: "UTC".into(),
            dtstart: start,
            dtend: start + Duration::hours(2),
            recurrence: Some(domain::Recurrence {
                rrule: "FREQ=WEEKLY;BYDAY=TU".into(),
                exdates: vec![],
                rdates: vec![],
            }),
            location: domain::Location::default(),
            federate: true,
        },
    )
    .await
    .unwrap();
    drop(conn);
    regenerate_event(&state.db, &event, state.cfg.feed_window, start)
        .await
        .unwrap();
    event
}

async fn queued_job_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM underway.task")
        .fetch_one(pool)
        .await
        .unwrap()
}

// --- Transactional enqueue (acceptance §5.9) -----------------------------------

#[sqlx::test(migrations = "../storage/migrations")]
async fn rsvp_write_and_email_job_commit_atomically(pool: PgPool) {
    let state = app_state(pool.clone()).await;
    let event = weekly_event(&state).await;
    let instance = {
        let mut conn = pool.acquire().await.unwrap();
        InstanceRepo::list_for_event(&mut conn, event.id)
            .await
            .unwrap()[0]
            .clone()
    };
    let baseline = queued_job_count(&pool).await;

    // Rollback removes both the RSVP and its job.
    {
        let mut tx = pool.begin().await.unwrap();
        let attendee = AttendeeRepo::create(
            &mut tx,
            &NewAttendee {
                instance_id: instance.id,
                alias: "gone".into(),
                email: "gone@example.org".into(),
                phone: None,
                status: RsvpStatus::Going,
                email_notifications_opt_in: false,
                sms_notifications_opt_in: false,
            },
        )
        .await
        .unwrap();
        state
            .jobs
            .email
            .enqueue_using(
                &mut *tx,
                &EmailInput::Confirmation {
                    attendee_id: attendee.id.0,
                },
            )
            .await
            .unwrap();
        tx.rollback().await.unwrap();
    }
    let mut conn = pool.acquire().await.unwrap();
    let contacts = AttendeeRepo::list_contacts(&mut conn, instance.id)
        .await
        .unwrap();
    assert!(contacts.is_empty(), "rollback must remove the RSVP");
    assert_eq!(
        queued_job_count(&pool).await,
        baseline,
        "rollback must remove the queued job"
    );

    // Commit keeps both.
    let mut tx = pool.begin().await.unwrap();
    let attendee = AttendeeRepo::create(
        &mut tx,
        &NewAttendee {
            instance_id: instance.id,
            alias: "kept".into(),
            email: "kept@example.org".into(),
            phone: None,
            status: RsvpStatus::Going,
            email_notifications_opt_in: false,
            sms_notifications_opt_in: false,
        },
    )
    .await
    .unwrap();
    state
        .jobs
        .email
        .enqueue_using(
            &mut *tx,
            &EmailInput::Confirmation {
                attendee_id: attendee.id.0,
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let contacts = AttendeeRepo::list_contacts(&mut conn, instance.id)
        .await
        .unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(queued_job_count(&pool).await, baseline + 1);
}

// --- Override precedence across reschedule (acceptance §5.3) --------------------

#[sqlx::test(migrations = "../storage/migrations")]
async fn series_reschedule_preserves_detached_override_and_its_rsvps(pool: PgPool) {
    let state = app_state(pool.clone()).await;
    let event = weekly_event(&state).await;
    let mut conn = pool.acquire().await.unwrap();
    let instances = InstanceRepo::list_for_event(&mut conn, event.id)
        .await
        .unwrap();
    assert!(instances.len() > 3, "weekly series must materialize");

    // Organizer moves the second night an hour later → detached override.
    let target = &instances[1];
    let moved_start = target.start + Duration::hours(1);
    let moved = InstanceRepo::override_instance(
        &mut conn,
        target.id,
        &storage::InstanceOverride {
            start: Some(moved_start),
            end: Some(moved_start + Duration::hours(2)),
            title_override: Some(Some("special edition".into())),
            description_override: None,
        },
    )
    .await
    .unwrap();
    assert!(moved.detached);

    // A confirmed RSVP accretes on the moved night.
    let attendee = AttendeeRepo::create(
        &mut conn,
        &NewAttendee {
            instance_id: moved.id,
            alias: "loyal fan".into(),
            email: "fan@example.org".into(),
            phone: None,
            status: RsvpStatus::Going,
            email_notifications_opt_in: false,
            sms_notifications_opt_in: false,
        },
    )
    .await
    .unwrap();
    AttendeeRepo::confirm(&mut conn, attendee.id).await.unwrap();

    // Series-level reschedule: Tuesdays → Thursdays.
    let update = storage::EventUpdate {
        title: event.title.clone(),
        description: String::new(),
        timezone: "UTC".into(),
        dtstart: event.dtstart,
        dtend: event.dtend,
        recurrence: Some(domain::Recurrence {
            rrule: "FREQ=WEEKLY;BYDAY=TH".into(),
            exdates: vec![],
            rdates: vec![],
        }),
        location: domain::Location::default(),
        federate: true,
    };
    let updated = EventRepo::update(&mut conn, event.id, &update)
        .await
        .unwrap();
    drop(conn);
    regenerate_event(&state.db, &updated, state.cfg.feed_window, event.dtstart)
        .await
        .unwrap();

    // The detached override survives exactly as it stood (DESIGN §5).
    let mut conn = pool.acquire().await.unwrap();
    let survivor = InstanceRepo::get(&mut conn, moved.id).await.unwrap();
    assert!(survivor.detached);
    assert_eq!(survivor.start, moved_start);
    assert_eq!(survivor.title_override.as_deref(), Some("special edition"));
    assert_eq!(survivor.status, domain::InstanceStatus::Scheduled);

    // Its RSVP is intact and still publicly counted.
    let (attendees, counts) = AttendeeRepo::public_attendance(&mut conn, moved.id)
        .await
        .unwrap();
    assert_eq!(attendees.len(), 1);
    assert_eq!(counts.going, 1);

    // The rest of the series follows the new rule (Thursdays = Tuesday
    // instants shifted; just assert some undetached instance moved).
    let after = InstanceRepo::list_for_event(&mut conn, event.id)
        .await
        .unwrap();
    assert!(
        after.iter().any(|i| !i.detached
            && i.status == domain::InstanceStatus::Scheduled
            && i.start != i.original_start
            || !i.detached && i.start.date_naive().format("%u").to_string() == "4"),
        "undetached instances must follow the new rule"
    );
}

// --- Auth gating on every private service (acceptance §5.5/§5.6) ----------------

#[sqlx::test(migrations = "../storage/migrations")]
async fn every_private_rpc_rejects_unauthenticated_callers(pool: PgPool) {
    use server::proto::events::v1::attachment_service_server::AttachmentService;
    use server::proto::events::v1::calendar_source_service_server::CalendarSourceService;
    use server::proto::events::v1::link_service_server::LinkService;

    let state = app_state(pool.clone()).await;
    let events = EventsSvc {
        state: state.clone(),
    };
    let rsvp = RsvpSvc {
        state: state.clone(),
    };
    let links = server::grpc::links_svc::LinksSvc {
        state: state.clone(),
    };
    let sources = server::grpc::sources_svc::SourcesSvc {
        state: state.clone(),
    };
    let atts = server::grpc::attachments_svc::AttachmentsSvc {
        state: state.clone(),
    };
    let auth = AuthSvc {
        state: state.clone(),
    };

    let unauth = |code: Code| assert_eq!(code, Code::Unauthenticated);

    unauth(
        events
            .list_events(Request::new(pb::ListEventsRequest {
                from: None,
                until: None,
            }))
            .await
            .unwrap_err()
            .code(),
    );
    unauth(
        events
            .create_event(Request::new(pb::CreateEventRequest::default()))
            .await
            .unwrap_err()
            .code(),
    );
    unauth(
        events
            .delete_event(Request::new(pb::DeleteEventRequest {
                id: EventId::new().to_string(),
            }))
            .await
            .unwrap_err()
            .code(),
    );
    // The organizer contact path 401s without a session (acceptance §5.5).
    unauth(
        rsvp.list_attendee_contacts(Request::new(pb::ListAttendeeContactsRequest {
            instance_id: InstanceId::new().to_string(),
        }))
        .await
        .unwrap_err()
        .code(),
    );
    unauth(
        links
            .create_link(Request::new(pb::CreateLinkRequest::default()))
            .await
            .unwrap_err()
            .code(),
    );
    unauth(
        sources
            .list_sources(Request::new(pb::ListSourcesRequest {}))
            .await
            .unwrap_err()
            .code(),
    );
    unauth(
        atts.start_upload(Request::new(pb::StartUploadRequest::default()))
            .await
            .unwrap_err()
            .code(),
    );
    unauth(
        auth.change_password(Request::new(pb::ChangePasswordRequest::default()))
            .await
            .unwrap_err()
            .code(),
    );

    // With a session the same call passes the gate.
    let metadata = login_metadata(&state).await;
    events
        .list_events(with_metadata(
            &metadata,
            pb::ListEventsRequest {
                from: None,
                until: None,
            },
        ))
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../storage/migrations")]
async fn login_flow_sets_cookie_and_is_rate_limited(pool: PgPool) {
    let state = app_state(pool.clone()).await;
    {
        let mut conn = pool.acquire().await.unwrap();
        storage::AdminCredentialRepo::seed_if_empty(&mut conn, "admin", "correct-horse-battery")
            .await
            .unwrap();
    }
    let auth = AuthSvc {
        state: state.clone(),
    };

    // Successful login issues an httpOnly Secure session cookie.
    let resp = auth
        .login(Request::new(pb::LoginRequest {
            username: "admin".into(),
            password: "correct-horse-battery".into(),
        }))
        .await
        .unwrap();
    let cookie = resp
        .metadata()
        .get("set-cookie")
        .expect("login must set the session cookie")
        .to_str()
        .unwrap()
        .to_owned();
    assert!(cookie.contains("grangehall_session="));
    assert!(cookie.contains("HttpOnly"));

    // The cookie authenticates GetSession.
    let mut metadata = tonic::metadata::MetadataMap::new();
    let pair = cookie.split(';').next().unwrap().to_owned();
    metadata.insert("cookie", pair.parse().unwrap());
    let session = auth
        .get_session(with_metadata(&metadata, pb::GetSessionRequest {}))
        .await
        .unwrap()
        .into_inner();
    assert!(session.authenticated);
    assert_eq!(session.username, "admin");

    // Brute force: attempts beyond the window limit are refused before
    // credential verification (DESIGN §6.3). One success above + nine
    // failures below exhaust the 10-attempt window.
    for _ in 0..9 {
        let err = auth
            .login(Request::new(pb::LoginRequest {
                username: "admin".into(),
                password: "wrong".into(),
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code(), Code::Unauthenticated);
    }
    let err = auth
        .login(Request::new(pb::LoginRequest {
            username: "admin".into(),
            password: "correct-horse-battery".into(),
        }))
        .await
        .unwrap_err();
    assert_eq!(err.code(), Code::ResourceExhausted);
}

// --- RSVP flow through the RPCs -------------------------------------------------

#[sqlx::test(migrations = "../storage/migrations")]
async fn rsvp_create_confirm_and_public_attendance(pool: PgPool) {
    let state = app_state(pool.clone()).await;
    let event = weekly_event(&state).await;
    let instance_id = {
        let mut conn = pool.acquire().await.unwrap();
        InstanceRepo::list_for_event(&mut conn, event.id)
            .await
            .unwrap()[0]
            .id
    };
    let rsvp = RsvpSvc {
        state: state.clone(),
    };

    let created = rsvp
        .create_rsvp(Request::new(pb::CreateRsvpRequest {
            instance_id: instance_id.to_string(),
            alias: "dana".into(),
            email: "dana@example.org".into(),
            phone: None,
            status: pb::RsvpStatus::Going as i32,
            email_notifications_opt_in: true,
            sms_notifications_opt_in: false,
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(created.state, pb::RsvpState::Pending as i32);

    // Pending: invisible publicly.
    let attendance = rsvp
        .get_public_attendance(Request::new(pb::GetPublicAttendanceRequest {
            instance_id: instance_id.to_string(),
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(attendance.going_count, 0);
    assert!(attendance.attendees.is_empty());

    // Confirm with the emailed token (issued directly here; the worker
    // does the same thing through the email job).
    let token = {
        let mut conn = pool.acquire().await.unwrap();
        let attendee_id: domain::AttendeeId = created.rsvp_id.parse::<uuid::Uuid>().unwrap().into();
        MagicLinkRepo::issue(
            &mut conn,
            attendee_id,
            MagicLinkPurpose::ConfirmEmail,
            Duration::hours(48),
        )
        .await
        .unwrap()
    };
    let confirmed = rsvp
        .confirm_rsvp(Request::new(pb::ConfirmRsvpRequest {
            token: token.clone(),
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        confirmed.rsvp.as_ref().unwrap().state,
        pb::RsvpState::Confirmed as i32
    );
    assert!(!confirmed.edit_token.is_empty());

    // Confirmation tokens are single-use.
    let err = rsvp
        .confirm_rsvp(Request::new(pb::ConfirmRsvpRequest { token }))
        .await
        .unwrap_err();
    assert_eq!(err.code(), Code::NotFound);

    // Now publicly visible: alias + count only.
    let attendance = rsvp
        .get_public_attendance(Request::new(pb::GetPublicAttendanceRequest {
            instance_id: instance_id.to_string(),
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(attendance.going_count, 1);
    assert_eq!(attendance.attendees[0].alias, "dana");

    // Self-service edit via the returned edit token; the mutation hands
    // back a fresh token.
    let updated = rsvp
        .update_self_rsvp(Request::new(pb::UpdateSelfRsvpRequest {
            token: confirmed.edit_token.clone(),
            alias: Some("dana v2".into()),
            status: Some(pb::RsvpStatus::Maybe as i32),
            phone: None,
            email_notifications_opt_in: None,
            sms_notifications_opt_in: None,
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(updated.rsvp.as_ref().unwrap().alias, "dana v2");
    assert_ne!(updated.edit_token, confirmed.edit_token);

    // Organizer contact path (authenticated) sees the email.
    let metadata = login_metadata(&state).await;
    let contacts = rsvp
        .list_attendee_contacts(with_metadata(
            &metadata,
            pb::ListAttendeeContactsRequest {
                instance_id: instance_id.to_string(),
            },
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(contacts.attendees[0].email, "dana@example.org");
}

#[sqlx::test(migrations = "../storage/migrations")]
async fn rsvp_endpoint_is_rate_limited_per_source(pool: PgPool) {
    let state = app_state(pool.clone()).await;
    let event = weekly_event(&state).await;
    let instance_id = {
        let mut conn = pool.acquire().await.unwrap();
        InstanceRepo::list_for_event(&mut conn, event.id)
            .await
            .unwrap()[0]
            .id
    };
    let rsvp = RsvpSvc {
        state: state.clone(),
    };

    let mut metadata = tonic::metadata::MetadataMap::new();
    metadata.insert("x-forwarded-for", "203.0.113.9".parse().unwrap());
    let request = |i: u32| pb::CreateRsvpRequest {
        instance_id: instance_id.to_string(),
        alias: format!("bot{i}"),
        email: format!("bot{i}@example.org"),
        phone: None,
        status: pb::RsvpStatus::Going as i32,
        email_notifications_opt_in: false,
        sms_notifications_opt_in: false,
    };
    for i in 0..20 {
        rsvp.create_rsvp(with_metadata(&metadata, request(i)))
            .await
            .unwrap();
    }
    let err = rsvp
        .create_rsvp(with_metadata(&metadata, request(999)))
        .await
        .unwrap_err();
    assert_eq!(err.code(), Code::ResourceExhausted);

    // A different source key is unaffected.
    let mut other = tonic::metadata::MetadataMap::new();
    other.insert("x-forwarded-for", "198.51.100.7".parse().unwrap());
    rsvp.create_rsvp(with_metadata(&other, request(1000)))
        .await
        .unwrap();
}

// --- Ingest / re-sync / adopt survival through the sync path (§5.7) -------------

struct MockFeed {
    ics: std::sync::Mutex<String>,
}

#[async_trait]
impl CalendarFeedSource for MockFeed {
    async fn fetch(
        &self,
        _source: &domain::CalendarSource,
    ) -> Result<FetchOutcome, calsource::SourceError> {
        let parsed = ical::parse_feed(&self.ics.lock().unwrap()).expect("fixture parses");
        Ok(FetchOutcome::Fetched {
            events: parsed.events,
            rejected: vec![],
            etag: Some("\"v\"".into()),
            last_modified: None,
        })
    }
}

fn feed_ics(entries: &[(&str, i32, &str)]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//EN\r\n");
    for (uid, seq, title) in entries {
        out.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:{uid}\r\nSEQUENCE:{seq}\r\nSUMMARY:{title}\r\n\
             DTSTART:20260901T190000Z\r\nDTEND:20260901T210000Z\r\nEND:VEVENT\r\n"
        ));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

#[sqlx::test(migrations = "../storage/migrations")]
async fn resync_updates_mirrors_never_adopted_and_cancels_vanished(pool: PgPool) {
    let state = app_state(pool.clone()).await;
    let source_id: SourceId = {
        let mut conn = pool.acquire().await.unwrap();
        storage::CalendarSourceRepo::create(&mut conn, "venue", "https://example.org/c.ics")
            .await
            .unwrap()
            .id
    };
    let feed = MockFeed {
        ics: std::sync::Mutex::new(feed_ics(&[
            ("uid-keep", 0, "stays a mirror"),
            ("uid-adopt", 0, "gets adopted"),
            ("uid-vanish", 0, "will vanish"),
        ])),
    };

    // First sync: three mirrors, each with a materialized occurrence.
    sync_source(&pool, &feed, source_id, state.cfg.feed_window)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let events = EventRepo::list_by_source(&mut conn, source_id)
        .await
        .unwrap();
    assert_eq!(events.len(), 3);
    for e in &events {
        assert_eq!(e.ownership, domain::EventOwnership::Mirror);
        let instances = InstanceRepo::list_for_event(&mut conn, e.id).await.unwrap();
        assert_eq!(instances.len(), 1, "ingested event must materialize");
    }

    // Adopt one (PRD §6.3) and locally edit its title.
    let adopted = events
        .iter()
        .find(|e| e.ical_uid.as_deref() == Some("uid-adopt"))
        .unwrap();
    EventRepo::adopt(&mut conn, adopted.id).await.unwrap();
    EventRepo::update(
        &mut conn,
        adopted.id,
        &storage::EventUpdate {
            title: "locally edited".into(),
            description: String::new(),
            timezone: adopted.timezone.clone(),
            dtstart: adopted.dtstart,
            dtend: adopted.dtend,
            recurrence: None,
            location: domain::Location::default(),
            federate: true,
        },
    )
    .await
    .unwrap();
    drop(conn);

    // Second sync: bumped sequence renames everything; uid-vanish is gone.
    *feed.ics.lock().unwrap() = feed_ics(&[
        ("uid-keep", 1, "renamed by feed"),
        ("uid-adopt", 5, "feed tries to clobber"),
    ]);
    sync_source(&pool, &feed, source_id, state.cfg.feed_window)
        .await
        .unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let events = EventRepo::list_by_source(&mut conn, source_id)
        .await
        .unwrap();
    let by_uid = |uid: &str| {
        events
            .iter()
            .find(|e| e.ical_uid.as_deref() == Some(uid))
            .unwrap()
    };
    // Mirror follows the feed (SEQUENCE advanced).
    assert_eq!(by_uid("uid-keep").title, "renamed by feed");
    // Adopted event survives untouched regardless of sequence (§5.7).
    assert_eq!(by_uid("uid-adopt").title, "locally edited");
    assert_eq!(by_uid("uid-adopt").status, domain::EventStatus::Scheduled);
    // Vanished mirror is cancelled, not deleted (provenance preserved).
    assert_eq!(by_uid("uid-vanish").status, domain::EventStatus::Cancelled);

    // Stale sequence never regresses a mirror.
    drop(conn);
    *feed.ics.lock().unwrap() = feed_ics(&[
        ("uid-keep", 0, "stale downgrade"),
        ("uid-adopt", 6, "still trying"),
    ]);
    sync_source(&pool, &feed, source_id, state.cfg.feed_window)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let events = EventRepo::list_by_source(&mut conn, source_id)
        .await
        .unwrap();
    let keep = events
        .iter()
        .find(|e| e.ical_uid.as_deref() == Some("uid-keep"))
        .unwrap();
    assert_eq!(
        keep.title, "renamed by feed",
        "stale SEQUENCE must be skipped"
    );
}
