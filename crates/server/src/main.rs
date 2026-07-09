// SPDX-License-Identifier: AGPL-3.0-only

//! grangehall server: single binary hosting both API surfaces, the static
//! frontend, and the embedded workers (DESIGN §2).

use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use underway::ZonedSchedule;

use server::config::Config;
use server::jobs::{self, ExpandInput, PollInput, PurgeInput};
use server::ratelimit::RateLimiter;
use server::state::AppState;

/// Request-serving pool ceiling.
const REQUEST_POOL_MAX: u32 = 10;
/// Worker pool ceiling — separate and bounded (DESIGN §8 pool isolation):
/// a worker backlog can exhaust only this pool, never request serving.
/// Each of the four queues holds two LISTEN connections (worker +
/// scheduler), so the floor is 8 persistent; the rest is headroom for
/// task transactions.
const WORKER_POOL_MAX: u32 = 16;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cfg = Arc::new(Config::from_env()?);

    let db = PgPoolOptions::new()
        .max_connections(REQUEST_POOL_MAX)
        .connect(&cfg.database_url)
        .await?;
    let worker_db = PgPoolOptions::new()
        .max_connections(WORKER_POOL_MAX)
        .connect(&cfg.database_url)
        .await?;

    // Schema first, then the queue's own tables (ADR-004).
    storage::MIGRATOR.run(&db).await?;
    underway::run_migrations(&db).await?;
    tracing::info!("migrations applied");

    seed_admin_credential(&db, &cfg).await?;

    tokio::fs::create_dir_all(&cfg.attachments_dir).await?;
    let store = Arc::new(attachments::LocalFsStore::new(&cfg.attachments_dir));
    let mailer: Arc<dyn notify::Mailer> = Arc::new(notify::ConsoleMailer);

    let jobs =
        Arc::new(jobs::build(worker_db, mailer, cfg.base_url.clone(), cfg.feed_window).await?);

    // Periodic schedules (DESIGN §8): the horizon roll, housekeeping, and
    // the source poller. On-demand work arrives via transactional enqueue.
    jobs.expansion
        .schedule(
            &ZonedSchedule::new("0 17 3 * * *", "UTC")?,
            &ExpandInput { event_id: None },
        )
        .await?;
    jobs.purge
        .schedule(
            &ZonedSchedule::new("0 */10 * * * *", "UTC")?,
            &PurgeInput {},
        )
        .await?;
    jobs.poll
        .schedule(
            &ZonedSchedule::new("0 3,18,33,48 * * * *", "UTC")?,
            &PollInput {},
        )
        .await?;

    // Bring the horizon current immediately (fresh boot or long downtime).
    jobs.expansion
        .enqueue(&ExpandInput { event_id: None })
        .await?;

    // Start workers + schedulers; handles keep them alive for the
    // process lifetime (the axum server below is the foreground task).
    let _email_handle = jobs.email.start();
    let _expansion_handle = jobs.expansion.start();
    let _purge_handle = jobs.purge.start();
    let _poll_handle = jobs.poll.start();

    let state = AppState {
        db,
        cfg: cfg.clone(),
        store,
        jobs,
        fetcher: Arc::new(calsource::IcalSubscriptionSource::new()),
        // Login: brute-force throttle (DESIGN §6.3).
        login_limiter: Arc::new(RateLimiter::new(10, std::time::Duration::from_secs(300))),
        // Public RSVP endpoint (DESIGN §6.4).
        rsvp_limiter: Arc::new(RateLimiter::new(20, std::time::Duration::from_secs(60))),
    };

    let router = server::app::router(state);
    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr).await?;
    tracing::info!(addr = %cfg.bind_addr, "serving");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// First-boot credential seeding (ADR-003): env → argon2id → row; the
/// env password is never consulted again once the row exists. An empty
/// table with no configuration refuses to start.
async fn seed_admin_credential(db: &sqlx::PgPool, cfg: &Config) -> anyhow::Result<()> {
    let mut conn = db.acquire().await?;
    if storage::AdminCredentialRepo::exists(&mut conn).await? {
        return Ok(());
    }
    match (&cfg.admin_username, &cfg.admin_password) {
        (Some(username), Some(password)) => {
            storage::AdminCredentialRepo::seed_if_empty(&mut conn, username, password).await?;
            tracing::info!(username = %username, "admin credential seeded (first boot)");
            Ok(())
        }
        _ => anyhow::bail!(
            "no admin credential exists and ADMIN_USERNAME/ADMIN_PASSWORD are unset; \
             set both for first boot (ADR-003)"
        ),
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
