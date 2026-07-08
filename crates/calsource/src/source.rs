// SPDX-License-Identifier: AGPL-3.0-only

//! The v1 source implementation: an iCalendar subscription feed fetched
//! over HTTP with conditional GET (DESIGN §3 "conditional fetch-and-diff").

use async_trait::async_trait;
use ical::ParsedEvent;

use crate::{SourceError, sanitize_events};

/// Cap on a fetched feed body, enforced while streaming.
pub const MAX_FEED_BYTES: usize = 10 * 1024 * 1024;

/// Result of polling a source.
#[derive(Debug, Clone, PartialEq)]
pub enum FetchOutcome {
    /// The feed's validators matched (HTTP 304); nothing to do, and the
    /// stored etag/last_modified remain valid.
    NotModified,
    /// A fresh body was fetched, parsed, and sanitized.
    Fetched {
        events: Vec<ParsedEvent>,
        /// Events the sanitizer or parser refused, for sync-status
        /// reporting.
        rejected: Vec<String>,
        /// New cache validators to store for the next conditional GET.
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// The calendar-source abstraction (DESIGN §4). The future CalDAV
/// implementation is a second implementor of this trait (DESIGN §12); call
/// sites depend only on the trait.
#[async_trait]
pub trait CalendarFeedSource: Send + Sync {
    async fn fetch(&self, source: &domain::CalendarSource) -> Result<FetchOutcome, SourceError>;
}

/// iCal subscription over HTTP. Sends If-None-Match / If-Modified-Since
/// from the source's stored validators; enforces [`MAX_FEED_BYTES`] while
/// reading; parses and sanitizes before returning.
#[derive(Debug, Clone)]
pub struct IcalSubscriptionSource {
    client: reqwest::Client,
}

impl IcalSubscriptionSource {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(concat!("grangehall/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("static client configuration cannot fail");
        Self { client }
    }
}

impl Default for IcalSubscriptionSource {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CalendarFeedSource for IcalSubscriptionSource {
    async fn fetch(&self, source: &domain::CalendarSource) -> Result<FetchOutcome, SourceError> {
        let mut req = self.client.get(&source.url);
        if let Some(etag) = &source.etag {
            req = req.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        if let Some(lm) = &source.last_modified {
            req = req.header(reqwest::header::IF_MODIFIED_SINCE, lm);
        }

        let resp = req.send().await?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(FetchOutcome::NotModified);
        }
        if !resp.status().is_success() {
            return Err(SourceError::Status(resp.status().as_u16()));
        }

        let header = |name: reqwest::header::HeaderName| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let etag = header(reqwest::header::ETAG);
        let last_modified = header(reqwest::header::LAST_MODIFIED);

        // Stream the body under the size cap rather than trusting
        // Content-Length.
        let mut body: Vec<u8> = Vec::new();
        let mut resp = resp;
        while let Some(chunk) = resp.chunk().await? {
            if body.len() + chunk.len() > MAX_FEED_BYTES {
                return Err(SourceError::TooLarge {
                    limit: MAX_FEED_BYTES,
                });
            }
            body.extend_from_slice(&chunk);
        }

        let text = String::from_utf8_lossy(&body);
        let parsed = ical::parse_feed(&text)?;
        let sanitized = sanitize_events(parsed.events);

        let rejected = parsed
            .skipped
            .into_iter()
            .map(|s| {
                format!(
                    "{}: {}",
                    s.uid.unwrap_or_else(|| "<no uid>".into()),
                    s.reason
                )
            })
            .chain(
                sanitized
                    .rejected
                    .into_iter()
                    .map(|r| format!("{}: {}", r.uid, r.reason)),
            )
            .collect();

        Ok(FetchOutcome::Fetched {
            events: sanitized.events,
            rejected,
            etag,
            last_modified,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::{Router, routing::get};
    use chrono::Utc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const FEED: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//EN\r\nBEGIN:VEVENT\r\nUID:a@x\r\nDTSTART:20260310T190000Z\r\nDTEND:20260310T210000Z\r\nSUMMARY:Rope Lab\r\nSEQUENCE:1\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}/feed.ics")
    }

    fn source(url: String) -> domain::CalendarSource {
        domain::CalendarSource {
            id: domain::SourceId::new(),
            name: "test".into(),
            url,
            etag: None,
            last_modified: None,
            sync_status: domain::SyncStatus::Never,
            last_synced_at: None,
            last_error: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn fetches_and_returns_validators() {
        let app = Router::new().route(
            "/feed.ics",
            get(|| async {
                (
                    [
                        (header::ETAG, "\"v1\""),
                        (header::LAST_MODIFIED, "Tue, 10 Mar 2026 00:00:00 GMT"),
                    ],
                    FEED,
                )
            }),
        );
        let url = serve(app).await;
        let out = IcalSubscriptionSource::new()
            .fetch(&source(url))
            .await
            .unwrap();
        match out {
            FetchOutcome::Fetched {
                events,
                rejected,
                etag,
                last_modified,
            } => {
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].uid, "a@x");
                assert_eq!(rejected, Vec::<String>::new());
                assert_eq!(etag.as_deref(), Some("\"v1\""));
                assert_eq!(
                    last_modified.as_deref(),
                    Some("Tue, 10 Mar 2026 00:00:00 GMT")
                );
            }
            other => panic!("expected Fetched, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn conditional_get_sends_validators_and_304_short_circuits() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let app = Router::new().route(
            "/feed.ics",
            get(move |headers: HeaderMap| {
                let hits = hits_clone.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if headers
                        .get(header::IF_NONE_MATCH)
                        .is_some_and(|v| v == "\"v1\"")
                    {
                        assert!(
                            headers.contains_key(header::IF_MODIFIED_SINCE),
                            "both validators must be sent"
                        );
                        return (StatusCode::NOT_MODIFIED, [(header::ETAG, "\"v1\"")], "")
                            .into_response();
                    }
                    ([(header::ETAG, "\"v1\"")], FEED).into_response()
                }
            }),
        );
        use axum::response::IntoResponse;
        let url = serve(app).await;
        let fetcher = IcalSubscriptionSource::new();

        // First poll: no validators stored yet → full fetch.
        let mut src = source(url);
        let out = fetcher.fetch(&src).await.unwrap();
        let FetchOutcome::Fetched { etag, .. } = out else {
            panic!("expected Fetched");
        };

        // Second poll with stored validators → 304, nothing re-parsed.
        src.etag = etag;
        src.last_modified = Some("Tue, 10 Mar 2026 00:00:00 GMT".into());
        let out = fetcher.fetch(&src).await.unwrap();
        assert_eq!(out, FetchOutcome::NotModified);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn http_error_statuses_are_reported() {
        let app = Router::new().route(
            "/feed.ics",
            get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        );
        let url = serve(app).await;
        let err = IcalSubscriptionSource::new()
            .fetch(&source(url))
            .await
            .unwrap_err();
        assert!(matches!(err, SourceError::Status(500)));
    }

    #[tokio::test]
    async fn oversized_feed_is_rejected_while_streaming() {
        let app = Router::new().route(
            "/feed.ics",
            get(|| async { "X".repeat(MAX_FEED_BYTES + 1024) }),
        );
        let url = serve(app).await;
        let err = IcalSubscriptionSource::new()
            .fetch(&source(url))
            .await
            .unwrap_err();
        assert!(matches!(err, SourceError::TooLarge { .. }));
    }
}
