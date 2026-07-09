// SPDX-License-Identifier: AGPL-3.0-only

//! The embedded workers on the `underway` queue (DESIGN §8): RSVP email
//! delivery, recurrence expansion (on-demand + scheduled horizon roll),
//! pending-RSVP purge / session sweep, and the calendar-source poller.
//!
//! All jobs are built on the WORKER pool — a separate, bounded pool from
//! request serving (DESIGN §8 pool isolation). Enqueues from RPC handlers
//! use `enqueue_using` with the caller's transaction, so a state change
//! and its job commit or roll back together (transactional enqueue).
//!
//! Magic-link tokens are minted inside the email job's own transaction —
//! never carried in a job payload — so no plaintext capability ever sits
//! in a queue row.

use std::sync::Arc;

use calsource::IcalSubscriptionSource;
use chrono::{Duration, Utc};
use domain::{AttendeeId, EventId, FeedWindow, MagicLinkPurpose};
use notify::Mailer;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use underway::job::Context;
use underway::task::ToTaskResult;
use underway::{Job, To};
use uuid::Uuid;

use crate::regen::regenerate_event;
use crate::sync::sync_source;

/// Pending RSVPs are purged after this window (DESIGN §6.2 "bounded
/// timeout"); confirmation links expire with it.
pub const PENDING_TTL_HOURS: i64 = 48;
/// Self-edit links live longer: they are re-issued on every use.
pub const EDIT_LINK_TTL_DAYS: i64 = 30;

/// Advisory lock keys guarding the periodic jobs against a second
/// instance double-processing (DESIGN §8; inert at single-instance v1).
const LOCK_EXPANSION_ROLL: i64 = 0x6772_616e_6765_0001;
const LOCK_POLL: i64 = 0x6772_616e_6765_0002;
const LOCK_PURGE: i64 = 0x6772_616e_6765_0003;

// --- Email job ---------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EmailInput {
    /// The RSVP confirmation email (pending → confirmed gate).
    Confirmation { attendee_id: Uuid },
    /// A fresh self-service edit link.
    EditLink { attendee_id: Uuid },
}

#[derive(Clone)]
pub struct EmailState {
    pub mailer: Arc<dyn Mailer>,
    pub base_url: String,
}

pub type EmailJob = Job<EmailInput, EmailState>;

async fn email_step(cx: Context<EmailState>, input: EmailInput) -> underway::task::Result<To<()>> {
    let Context { state, mut tx, .. } = cx;
    let (attendee_id, purpose) = match &input {
        EmailInput::Confirmation { attendee_id } => {
            (AttendeeId(*attendee_id), MagicLinkPurpose::ConfirmEmail)
        }
        EmailInput::EditLink { attendee_id } => {
            (AttendeeId(*attendee_id), MagicLinkPurpose::EditRsvp)
        }
    };

    // The RSVP may have been purged or self-cancelled since enqueue;
    // nothing to send then.
    let attendee = match storage::AttendeeRepo::get(&mut tx, attendee_id).await {
        Ok(a) => a,
        Err(storage::StorageError::NotFound) => {
            tx.commit().await.retryable()?;
            return To::done();
        }
        Err(e) => return Err(e).retryable(),
    };
    let instance = storage::InstanceRepo::get(&mut tx, attendee.instance_id)
        .await
        .retryable()?;
    let event = storage::EventRepo::get(&mut tx, instance.event_id)
        .await
        .retryable()?;
    let title = instance
        .title_override
        .clone()
        .unwrap_or_else(|| event.title.clone());

    let ttl = match purpose {
        MagicLinkPurpose::ConfirmEmail => Duration::hours(PENDING_TTL_HOURS),
        MagicLinkPurpose::EditRsvp => Duration::days(EDIT_LINK_TTL_DAYS),
    };
    let token = storage::MagicLinkRepo::issue(&mut tx, attendee.id, purpose, ttl)
        .await
        .retryable()?;

    let email = match input {
        EmailInput::Confirmation { .. } => {
            notify::confirmation_email(&attendee.email, &title, &state.base_url, &token)
        }
        EmailInput::EditLink { .. } => {
            notify::edit_link_email(&attendee.email, &title, &state.base_url, &token)
        }
    };
    state.mailer.send(&email).await.retryable()?;

    tx.commit().await.retryable()?;
    To::done()
}

// --- Expansion job -----------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpandInput {
    /// One series to regenerate, or `None` for the scheduled horizon roll
    /// over every recurring event.
    pub event_id: Option<Uuid>,
}

#[derive(Clone)]
pub struct ExpandState {
    pub pool: PgPool,
    pub feed_window: FeedWindow,
}

pub type ExpansionJob = Job<ExpandInput, ExpandState>;

async fn expand_step(
    cx: Context<ExpandState>,
    input: ExpandInput,
) -> underway::task::Result<To<()>> {
    let Context { state, mut tx, .. } = cx;
    let now = Utc::now();
    match input.event_id {
        Some(id) => {
            let event = match storage::EventRepo::get(&mut tx, EventId(id)).await {
                Ok(e) => e,
                Err(storage::StorageError::NotFound) => {
                    tx.commit().await.retryable()?;
                    return To::done();
                }
                Err(e) => return Err(e).retryable(),
            };
            tx.commit().await.retryable()?;
            regenerate_event(&state.pool, &event, state.feed_window, now)
                .await
                .retryable()?;
        }
        None => {
            // Horizon roll: guarded so two instances never double-expand.
            let got_lock: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
                .bind(LOCK_EXPANSION_ROLL)
                .fetch_one(&mut *tx)
                .await
                .retryable()?;
            if !got_lock {
                tx.commit().await.retryable()?;
                return To::done();
            }
            let events = storage::EventRepo::list(&mut tx).await.retryable()?;
            for event in &events {
                regenerate_event(&state.pool, event, state.feed_window, now)
                    .await
                    .retryable()?;
            }
            tx.commit().await.retryable()?;
        }
    }
    To::done()
}

// --- Purge / housekeeping job --------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurgeInput {}

async fn purge_step(cx: Context<()>, _input: PurgeInput) -> underway::task::Result<To<()>> {
    let Context { mut tx, .. } = cx;
    let got_lock: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(LOCK_PURGE)
        .fetch_one(&mut *tx)
        .await
        .retryable()?;
    if !got_lock {
        tx.commit().await.retryable()?;
        return To::done();
    }
    let purged = storage::AttendeeRepo::purge_expired_pending(
        &mut tx,
        Utc::now(),
        Duration::hours(PENDING_TTL_HOURS),
    )
    .await
    .retryable()?;
    let swept = storage::SessionRepo::sweep(&mut tx).await.retryable()?;
    if purged > 0 || swept > 0 {
        tracing::info!(
            purged,
            swept,
            "housekeeping: purged pending RSVPs / swept sessions"
        );
    }
    tx.commit().await.retryable()?;
    To::done()
}

pub type PurgeJob = Job<PurgeInput, ()>;

// --- Source poller job ---------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PollInput {}

#[derive(Clone)]
pub struct PollState {
    pub pool: PgPool,
    pub feed_window: FeedWindow,
    pub fetcher: Arc<IcalSubscriptionSource>,
}

pub type PollJob = Job<PollInput, PollState>;

async fn poll_step(cx: Context<PollState>, _input: PollInput) -> underway::task::Result<To<()>> {
    let Context { state, mut tx, .. } = cx;
    let got_lock: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(LOCK_POLL)
        .fetch_one(&mut *tx)
        .await
        .retryable()?;
    if !got_lock {
        tx.commit().await.retryable()?;
        return To::done();
    }
    let sources = storage::CalendarSourceRepo::list(&mut tx)
        .await
        .retryable()?;
    tx.commit().await.retryable()?;

    for source in sources {
        // One bad feed must not fail the whole poll; its error is already
        // recorded on the source row by sync_source.
        if let Err(e) = sync_source(
            &state.pool,
            state.fetcher.as_ref(),
            source.id,
            state.feed_window,
        )
        .await
        {
            tracing::warn!(source = %source.id, error = %e, "scheduled sync failed");
        }
    }
    To::done()
}

// --- Assembly ------------------------------------------------------------------

/// Handles to every job, for transactional enqueue from RPC handlers.
pub struct Jobs {
    pub email: EmailJob,
    pub expansion: ExpansionJob,
    pub purge: PurgeJob,
    pub poll: PollJob,
}

/// Builds every job on the bounded worker pool.
pub async fn build(
    worker_pool: PgPool,
    mailer: Arc<dyn Mailer>,
    base_url: String,
    feed_window: FeedWindow,
) -> Result<Jobs, underway::job::Error> {
    let email = Job::builder()
        .state(EmailState { mailer, base_url })
        .step(email_step)
        .name("email")
        .pool(worker_pool.clone())
        .build()
        .await?;

    let expansion = Job::builder()
        .state(ExpandState {
            pool: worker_pool.clone(),
            feed_window,
        })
        .step(expand_step)
        .name("expansion")
        .pool(worker_pool.clone())
        .build()
        .await?;

    let purge = Job::builder()
        .step(purge_step)
        .name("purge")
        .pool(worker_pool.clone())
        .build()
        .await?;

    let poll = Job::builder()
        .state(PollState {
            pool: worker_pool.clone(),
            feed_window,
            fetcher: Arc::new(IcalSubscriptionSource::new()),
        })
        .step(poll_step)
        .name("poll")
        .pool(worker_pool)
        .build()
        .await?;

    Ok(Jobs {
        email,
        expansion,
        purge,
        poll,
    })
}
