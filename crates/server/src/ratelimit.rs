// SPDX-License-Identifier: AGPL-3.0-only

//! Fixed-window rate limiting for the two abuse-facing entry points:
//! login (DESIGN §6.3) and public RSVP creation (DESIGN §6.4). In-memory
//! is proportionate to a single-process, single-host deployment; the
//! structural defense for RSVPs is confirmation-gating, this is the
//! throttle.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct RateLimiter {
    window: Duration,
    max: u32,
    buckets: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            window,
            max,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Records one attempt for `key` and reports whether it is allowed.
    pub fn allow(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut buckets = self.buckets.lock().expect("rate limiter poisoned");
        // Opportunistic cleanup so the map cannot grow without bound
        // under a key-spraying flood.
        if buckets.len() > 10_000 {
            buckets.retain(|_, (start, _)| now.duration_since(*start) < self.window);
        }
        let entry = buckets.entry(key.to_owned()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= self.max
    }
}

/// The throttle key for a request: the edge-supplied client address when
/// present (the tunnel terminates TLS and sets it — DESIGN §9), else one
/// shared bucket. A missing header degrades to global throttling rather
/// than no throttling.
pub fn client_key(metadata: &tonic::metadata::MetadataMap) -> String {
    metadata
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|ip| ip.trim().to_owned())
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_max_then_blocks() {
        let rl = RateLimiter::new(3, Duration::from_secs(60));
        assert!(rl.allow("a"));
        assert!(rl.allow("a"));
        assert!(rl.allow("a"));
        assert!(!rl.allow("a"));
        // Other keys are unaffected.
        assert!(rl.allow("b"));
    }

    #[test]
    fn window_resets() {
        let rl = RateLimiter::new(1, Duration::from_millis(10));
        assert!(rl.allow("a"));
        assert!(!rl.allow("a"));
        std::thread::sleep(Duration::from_millis(15));
        assert!(rl.allow("a"));
    }
}
