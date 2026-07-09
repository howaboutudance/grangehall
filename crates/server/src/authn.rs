// SPDX-License-Identifier: AGPL-3.0-only

//! Session authentication at the private-API boundary (DESIGN §6.3).
//!
//! gRPC-Web calls are ordinary same-origin fetches, so the httpOnly
//! session cookie flows in the `cookie` header (surfaced as tonic
//! metadata) and `Set-Cookie` is issued through response metadata
//! (ADR-001). Every private RPC calls [`require_session`]; the public
//! RPCs never do.

use chrono::Duration;
use sqlx::PgPool;
use storage::SessionRepo;
use storage::auth::Session;
use tonic::Status;
use tonic::metadata::MetadataMap;

pub const SESSION_COOKIE: &str = "grangehall_session";
/// Sessions expire server-side after this long (DESIGN §6.3 "sessions
/// expire"); revocation can end them sooner.
pub const SESSION_TTL_HOURS: i64 = 24 * 7;

pub fn session_ttl() -> Duration {
    Duration::hours(SESSION_TTL_HOURS)
}

/// Extracts the session token from the request's cookie header.
pub fn session_token(metadata: &MetadataMap) -> Option<String> {
    let cookies = metadata.get("cookie")?.to_str().ok()?;
    cookies.split(';').find_map(|pair| {
        let (name, value) = pair.trim().split_once('=')?;
        (name == SESSION_COOKIE).then(|| value.to_owned())
    })
}

/// Admits the caller or fails with `Unauthenticated`. The privacy
/// guarantee hangs on this gate (DESIGN §6.3): every contact-bearing
/// read path calls it.
pub async fn require_session(db: &PgPool, metadata: &MetadataMap) -> Result<Session, Status> {
    let token = session_token(metadata)
        .ok_or_else(|| Status::unauthenticated("authentication required"))?;
    let mut conn = db.acquire().await.map_err(crate::error::sqlx_status)?;
    SessionRepo::validate(&mut conn, &token)
        .await
        .map_err(crate::error::storage_status)?
        .ok_or_else(|| Status::unauthenticated("authentication required"))
}

/// The `Set-Cookie` value establishing a session.
pub fn session_cookie(token: &str) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={}",
        SESSION_TTL_HOURS * 3600
    )
}

/// The `Set-Cookie` value clearing the session cookie (logout).
pub fn clear_session_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata_with_cookie(value: &str) -> MetadataMap {
        let mut m = MetadataMap::new();
        m.insert("cookie", value.parse().unwrap());
        m
    }

    #[test]
    fn extracts_the_session_cookie_among_others() {
        let m = metadata_with_cookie("theme=dark; grangehall_session=tok123; other=1");
        assert_eq!(session_token(&m).as_deref(), Some("tok123"));
    }

    #[test]
    fn absent_cookie_yields_none() {
        assert_eq!(session_token(&MetadataMap::new()), None);
        let m = metadata_with_cookie("theme=dark");
        assert_eq!(session_token(&m), None);
    }

    #[test]
    fn cookie_flags_are_locked_down() {
        let c = session_cookie("t");
        assert!(c.contains("HttpOnly"));
        assert!(c.contains("Secure"));
        assert!(c.contains("SameSite=Lax"));
    }
}
