// SPDX-License-Identifier: AGPL-3.0-only

//! Calendar-source sync orchestration: fetch (conditional GET) → plan
//! (pure, `calsource::plan_sync`) → apply through storage → record
//! bookkeeping. Shared by the SyncSource RPC and the polling worker.
//!
//! The ownership contract is enforced twice below the plan: the mirror
//! UPDATE statements carry `ownership = 'mirror'`, so even a wrong plan
//! could not clobber an adopted event (PRD §6.3).

use calsource::{CalendarFeedSource, FetchOutcome, FetchedSeries, group_by_uid, plan_sync};
use chrono::Utc;
use domain::{CalendarSource, EventStatus, FeedWindow, SourceId};
use ical::ParsedEvent;
use sqlx::PgPool;
use storage::{
    CalendarSourceRepo, EventRepo, InstanceOverride, InstanceRepo, NewEvent, NewMirrorEvent,
    SyncBookkeeping,
};

use crate::regen::{RegenError, regenerate_event};

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("fetch failed: {0}")]
    Fetch(#[from] calsource::SourceError),
    #[error(transparent)]
    Storage(#[from] storage::StorageError),
    #[error(transparent)]
    Regen(#[from] RegenError),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

fn new_event_fields(series: &FetchedSeries, source_id: SourceId) -> NewMirrorEvent {
    let e = series.to_new_event(source_id);
    NewMirrorEvent {
        source_id,
        ical_uid: series.master.uid.clone(),
        ical_sequence: Some(series.master.sequence),
        raw_ical: Some(series.master.raw_vevent.clone()),
        status: e.status,
        event: NewEvent {
            title: e.title,
            description: e.description,
            timezone: e.timezone,
            dtstart: e.dtstart,
            dtend: e.dtend,
            recurrence: e.recurrence,
            location: e.location,
            federate: e.federate,
        },
    }
}

/// Syncs one source end to end and records the outcome on its row.
/// Returns the updated source row. Fetch/apply errors are recorded as
/// sync status and then returned.
pub async fn sync_source(
    pool: &PgPool,
    fetcher: &dyn CalendarFeedSource,
    source_id: SourceId,
    feed_window: FeedWindow,
) -> Result<CalendarSource, SyncError> {
    let source = {
        let mut conn = pool.acquire().await?;
        CalendarSourceRepo::get(&mut conn, source_id).await?
    };

    match run_sync(pool, fetcher, &source, feed_window).await {
        Ok(bookkeeping) => {
            let mut conn = pool.acquire().await?;
            Ok(CalendarSourceRepo::record_sync(&mut conn, source_id, &bookkeeping).await?)
        }
        Err(e) => {
            let mut conn = pool.acquire().await?;
            CalendarSourceRepo::record_sync(
                &mut conn,
                source_id,
                &SyncBookkeeping::Error {
                    message: e.to_string(),
                },
            )
            .await?;
            Err(e)
        }
    }
}

async fn run_sync(
    pool: &PgPool,
    fetcher: &dyn CalendarFeedSource,
    source: &CalendarSource,
    feed_window: FeedWindow,
) -> Result<SyncBookkeeping, SyncError> {
    let outcome = fetcher.fetch(source).await?;
    let (events, etag, last_modified) = match outcome {
        FetchOutcome::NotModified => {
            return Ok(SyncBookkeeping::Ok {
                etag: None,
                last_modified: None,
            });
        }
        FetchOutcome::Fetched {
            events,
            rejected,
            etag,
            last_modified,
        } => {
            if !rejected.is_empty() {
                tracing::warn!(
                    source = %source.id,
                    rejected = rejected.len(),
                    "sync: components rejected by parser/sanitizer"
                );
            }
            (events, etag, last_modified)
        }
    };

    let (series, grouping_skips) = group_by_uid(events);
    let existing = {
        let mut conn = pool.acquire().await?;
        EventRepo::list_by_source(&mut conn, source.id).await?
    };
    let plan = plan_sync(source.id, series, &existing);
    for skip in plan.skips.iter().chain(&grouping_skips) {
        tracing::debug!(source = %source.id, uid = %skip.uid, reason = ?skip.reason, "sync skip");
    }

    let now = Utc::now();

    for series in &plan.creates {
        let new = new_event_fields(series, source.id);
        let mut tx = pool.begin().await?;
        let event = EventRepo::create_mirror(&mut tx, &new).await?;
        tx.commit().await?;
        regenerate_event(pool, &event, feed_window, now).await?;
        apply_overrides(pool, &event, &series.overrides).await?;
    }

    for update in &plan.updates {
        let mut existing = {
            let mut conn = pool.acquire().await?;
            EventRepo::get(&mut conn, update.event_id).await?
        };
        update.series.apply_update(&mut existing);
        let mirror_update = storage::MirrorUpdate {
            ical_sequence: Some(update.series.master.sequence),
            raw_ical: Some(update.series.master.raw_vevent.clone()),
            status: existing.status,
            event: storage::EventUpdate {
                title: existing.title.clone(),
                description: existing.description.clone(),
                timezone: existing.timezone.clone(),
                dtstart: existing.dtstart,
                dtend: existing.dtend,
                recurrence: existing.recurrence.clone(),
                location: existing.location.clone(),
                federate: existing.federate,
            },
        };
        let mut tx = pool.begin().await?;
        let updated = EventRepo::update_mirror(
            &mut tx,
            source.id,
            &update.series.master.uid,
            &mirror_update,
        )
        .await?;
        tx.commit().await?;
        // None: adopted between planning and applying — the SQL ownership
        // guard held; nothing more to do for this UID.
        if let Some(event) = updated {
            regenerate_event(pool, &event, feed_window, now).await?;
            apply_overrides(pool, &event, &update.series.overrides).await?;
        }
    }

    for event_id in &plan.cancels {
        let mut tx = pool.begin().await?;
        let event = EventRepo::get(&mut tx, *event_id).await?;
        // Guarded cancel: only while still a mirror (defense in depth).
        if let Some(uid) = event.ical_uid.as_deref()
            && EventRepo::cancel_mirror(&mut tx, source.id, uid)
                .await?
                .is_some()
        {
            InstanceRepo::cancel_all_for_event(&mut tx, *event_id).await?;
        }
        tx.commit().await?;
    }

    Ok(SyncBookkeeping::Ok {
        etag,
        last_modified,
    })
}

/// Applies a feed's RECURRENCE-ID override components onto materialized
/// occurrence rows, matching by the override's recurrence id against the
/// occurrence identity anchor. An override night becomes a detached
/// override, exactly like an organizer edit (DESIGN §5).
async fn apply_overrides(
    pool: &PgPool,
    event: &domain::Event,
    overrides: &[ParsedEvent],
) -> Result<(), SyncError> {
    if overrides.is_empty() {
        return Ok(());
    }
    let mut conn = pool.acquire().await?;
    let instances = InstanceRepo::list_for_event(&mut conn, event.id).await?;
    for ov in overrides {
        let Some(recurrence_id) = ov.recurrence_id else {
            continue;
        };
        let Some(target) = instances.iter().find(|i| i.original_start == recurrence_id) else {
            tracing::debug!(
                event = %event.id,
                recurrence_id = %recurrence_id,
                "override component matches no materialized occurrence; skipped"
            );
            continue;
        };
        if ov.status == EventStatus::Cancelled {
            InstanceRepo::cancel(&mut conn, target.id).await?;
            continue;
        }
        let patch = InstanceOverride {
            start: Some(ov.dtstart),
            end: Some(ov.dtend),
            title_override: (ov.title != event.title).then(|| Some(ov.title.clone())),
            description_override: (ov.description != event.description)
                .then(|| Some(ov.description.clone())),
        };
        InstanceRepo::override_instance(&mut conn, target.id, &patch).await?;
    }
    Ok(())
}
