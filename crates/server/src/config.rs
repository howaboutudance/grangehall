// SPDX-License-Identifier: AGPL-3.0-only

//! Deployment configuration from the environment (DESIGN §9: organization
//! identity and secrets are configuration, not data).

use domain::FeedWindow;

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    /// Public origin, embedded in emailed links and attachment URLs.
    pub base_url: String,
    /// First-boot admin credential (ADR-003); ignored once seeded.
    pub admin_username: Option<String>,
    pub admin_password: Option<String>,
    /// The one knob (DESIGN §5): the feed window, from which the
    /// materialization horizon is derived.
    pub feed_window: FeedWindow,
    /// Built frontend to serve (single origin); optional in dev where
    /// Vite serves it instead.
    pub frontend_dist: Option<String>,
    /// Local object-store root for attachment bytes.
    pub attachments_dir: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} must be set")]
    Missing(&'static str),
    #[error("{0} is not valid: {1}")]
    Invalid(&'static str, String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let get = |k: &'static str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let feed_window_months = match get("FEED_WINDOW_MONTHS") {
            Some(v) => v
                .parse::<u32>()
                .map_err(|e| ConfigError::Invalid("FEED_WINDOW_MONTHS", e.to_string()))?,
            None => FeedWindow::DEFAULT_MONTHS,
        };
        Ok(Self {
            database_url: get("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?,
            bind_addr: get("BIND_ADDR").unwrap_or_else(|| "0.0.0.0:8080".into()),
            base_url: get("PUBLIC_BASE_URL").unwrap_or_else(|| "http://localhost:8080".into()),
            admin_username: get("ADMIN_USERNAME"),
            admin_password: get("ADMIN_PASSWORD"),
            feed_window: FeedWindow::new(feed_window_months),
            frontend_dist: get("FRONTEND_DIST"),
            attachments_dir: get("ATTACHMENTS_DIR").unwrap_or_else(|| "./attachments-data".into()),
        })
    }
}
