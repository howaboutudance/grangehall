// SPDX-License-Identifier: AGPL-3.0-only

//! Shared application state handed to services and routes.

use std::sync::Arc;

use attachments::ObjectStore;
use calsource::IcalSubscriptionSource;
use sqlx::PgPool;

use crate::config::Config;
use crate::jobs::Jobs;
use crate::ratelimit::RateLimiter;

#[derive(Clone)]
pub struct AppState {
    /// Request-serving pool. The workers draw from their own bounded pool
    /// (DESIGN §8 pool isolation); services never touch that one.
    pub db: PgPool,
    pub cfg: Arc<Config>,
    pub store: Arc<dyn ObjectStore>,
    pub jobs: Arc<Jobs>,
    /// Shared conditional-GET fetcher for on-demand syncs.
    pub fetcher: Arc<IcalSubscriptionSource>,
    /// Login brute-force throttle (DESIGN §6.3).
    pub login_limiter: Arc<RateLimiter>,
    /// Public RSVP-endpoint throttle (DESIGN §6.4).
    pub rsvp_limiter: Arc<RateLimiter>,
}
