// SPDX-License-Identifier: AGPL-3.0-only

//! The public HTTP surface for calendar consumers (DESIGN §6.1): the
//! subscription feed, per-event downloads, attachment serving, plus the
//! health probe and the (session-gated) attachment upload target.
//! Federation endpoints join this router in Run 2.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use domain::EventId;
use storage::{AttachmentRepo, EventRepo, InstanceRepo, SessionRepo};

use crate::authn::SESSION_COOKIE;
use crate::grpc::attachments_svc::MAX_ATTACHMENT_BYTES;
use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/calendar.ics", get(feed))
        .route("/events/{id}/calendar.ics", get(event_ics))
        .route("/attachments/{prefix}/{rest}", get(serve_attachment))
        .route(
            "/api/uploads/{id}",
            put(upload).layer(axum::extract::DefaultBodyLimit::max(
                MAX_ATTACHMENT_BYTES as usize,
            )),
        )
        .with_state(state)
}

async fn healthz(State(state): State<AppState>) -> Response {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await
    {
        Ok(_) => (StatusCode::OK, "ok").into_response(),
        Err(e) => {
            tracing::error!(error = %e, "health check failed");
            (StatusCode::SERVICE_UNAVAILABLE, "database unreachable").into_response()
        }
    }
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::error!(error = %e, "public route failure");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

const ICS_CONTENT_TYPE: &str = "text/calendar; charset=utf-8";

/// The stable subscription feed (PRD §6.2): every event with its
/// materialized occurrences. The horizon guarantees the window the feed
/// commits to is exactly what is materialized (DESIGN §5).
async fn feed(State(state): State<AppState>) -> Response {
    let result = async {
        let mut conn = state.db.acquire().await?;
        let events = EventRepo::list(&mut conn).await?;
        let mut items = Vec::with_capacity(events.len());
        for event in &events {
            let instances = InstanceRepo::list_for_event(&mut conn, event.id).await?;
            items.push((event, instances));
        }
        let borrowed: Vec<(&domain::Event, &[domain::EventInstance])> =
            items.iter().map(|(e, i)| (*e, i.as_slice())).collect();
        Ok::<_, anyhow::Error>(ical::emit_feed(&borrowed, Some("Grange Hall")))
    }
    .await;
    match result {
        Ok(body) => ([(header::CONTENT_TYPE, ICS_CONTENT_TYPE)], body).into_response(),
        Err(e) => internal(e),
    }
}

/// Per-event download (PRD §6.2).
async fn event_ics(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let Ok(event_id) = id.parse::<EventId>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let result = async {
        let mut conn = state.db.acquire().await?;
        let event = match EventRepo::get(&mut conn, event_id).await {
            Ok(e) => e,
            Err(storage::StorageError::NotFound) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let instances = InstanceRepo::list_for_event(&mut conn, event.id).await?;
        Ok::<_, anyhow::Error>(Some(ical::emit_event(&event, &instances)))
    }
    .await;
    match result {
        Ok(Some(body)) => ([(header::CONTENT_TYPE, ICS_CONTENT_TYPE)], body).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => internal(e),
    }
}

/// Serves finalized attachment bytes. Attachments are public event page
/// content (like links); non-finalized rows are never served.
async fn serve_attachment(
    State(state): State<AppState>,
    Path((prefix, rest)): Path<(String, String)>,
) -> Response {
    let key = format!("{prefix}/{rest}");
    let row = async {
        let mut conn = state.db.acquire().await?;
        Ok::<_, anyhow::Error>(AttachmentRepo::get_by_key(&mut conn, &key).await?)
    }
    .await;
    let attachment = match row {
        Ok(Some(a)) => a,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return internal(e),
    };
    match state.store.get(&key).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, attachment.content_type.as_str()),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            bytes,
        )
            .into_response(),
        Err(attachments::StoreError::NotFound(_)) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => internal(e),
    }
}

/// The direct-upload target from StartUpload. Session-gated exactly like
/// the RPCs (uploading is an organizer operation); verifies the body
/// against the declared content hash before storing.
async fn upload(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Same session cookie the RPCs use.
    let token = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|cookies| {
            cookies.split(';').find_map(|pair| {
                let (name, value) = pair.trim().split_once('=')?;
                (name == SESSION_COOKIE).then(|| value.to_owned())
            })
        });
    let authed = match token {
        Some(token) => {
            let mut conn = match state.db.acquire().await {
                Ok(c) => c,
                Err(e) => return internal(e),
            };
            match SessionRepo::validate(&mut conn, &token).await {
                Ok(s) => s.is_some(),
                Err(e) => return internal(e),
            }
        }
        None => false,
    };
    if !authed {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let Ok(attachment_id) = id.parse::<domain::AttachmentId>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let attachment = {
        let mut conn = match state.db.acquire().await {
            Ok(c) => c,
            Err(e) => return internal(e),
        };
        match AttachmentRepo::get(&mut conn, attachment_id).await {
            Ok(a) => a,
            Err(storage::StorageError::NotFound) => return StatusCode::NOT_FOUND.into_response(),
            Err(e) => return internal(e),
        }
    };

    // The declared hash is the contract: reject bodies that don't match.
    if attachments::content_hash(&body) != attachment.sha256 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "body does not match the declared sha256",
        )
            .into_response();
    }
    match state.store.put(&attachment.storage_key, &body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}
