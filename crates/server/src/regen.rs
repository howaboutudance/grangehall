// SPDX-License-Identifier: AGPL-3.0-only

//! The regeneration driver: applies a `RegenerationPlan` to storage in
//! bounded transactions (DESIGN §5 — a daily-forever series edited at the
//! parent must never lock the events table during a rebuild).
//!
//! Pass 1 (preserve detached overrides) needs no writes at all: the plan
//! simply never mentions them, and the storage writers re-assert
//! `NOT detached` besides.

use chrono::{DateTime, Utc};
use domain::{Event, FeedWindow};
use recurrence::{InstanceUpdate, plan_regeneration};
use sqlx::PgPool;
use storage::{InstanceRepo, NewInstanceRow};

/// Occurrence rows written per transaction.
pub const CREATE_BATCH_SIZE: usize = 500;

#[derive(Debug, thiserror::Error)]
pub enum RegenError {
    #[error(transparent)]
    Recurrence(#[from] recurrence::RecurrenceError),
    #[error(transparent)]
    Storage(#[from] storage::StorageError),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

/// Recomputes and applies the occurrence cache for one event out to the
/// horizon derived from `feed_window` (the one knob, DESIGN §5).
pub async fn regenerate_event(
    pool: &PgPool,
    event: &Event,
    feed_window: FeedWindow,
    now: DateTime<Utc>,
) -> Result<(), RegenError> {
    let plan = {
        let mut conn = pool.acquire().await?;
        let existing = InstanceRepo::list_for_event(&mut conn, event.id).await?;
        let counts = InstanceRepo::attendee_counts(&mut conn, event.id).await?;
        plan_regeneration(event, &existing, &counts, now, feed_window)?
    };
    if plan.is_noop() {
        return Ok(());
    }

    // Updates and prunes touch existing rows only; bounded by the current
    // cache size. One transaction keeps align/cancel/prune consistent.
    let mut tx = pool.begin().await?;
    for update in &plan.updates {
        match update {
            InstanceUpdate::Align {
                id,
                original_start,
                start,
                end,
            } => InstanceRepo::align(&mut tx, *id, *original_start, *start, *end).await?,
            InstanceUpdate::MarkCancelled { id } => {
                InstanceRepo::mark_cancelled(&mut tx, *id).await?
            }
        }
    }
    InstanceRepo::prune(&mut tx, &plan.prunes).await?;
    tx.commit().await?;

    // Creates in bounded batches, each its own transaction. create_batch
    // is conflict-skipping, so a crash between batches re-runs cleanly.
    for batch in plan.create_batches(CREATE_BATCH_SIZE) {
        let rows: Vec<NewInstanceRow> = batch
            .iter()
            .map(|o| NewInstanceRow {
                event_id: event.id,
                original_start: o.original_start,
                start: o.start,
                end: o.end,
            })
            .collect();
        let mut tx = pool.begin().await?;
        InstanceRepo::create_batch(&mut tx, &rows).await?;
        tx.commit().await?;
    }
    Ok(())
}
