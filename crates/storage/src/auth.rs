// SPDX-License-Identifier: AGPL-3.0-only

//! The single admin credential (argon2id at rest, DESIGN §6.3) and
//! server-side revocable sessions.
//!
//! Passwords never exist at rest in any recoverable form: env → argon2id
//! PHC string → row (ADR-003). Session tokens are 256-bit random values;
//! only their SHA-256 lands in the table, so a database leak yields no
//! usable cookies.

use argon2::password_hash::{PasswordHash, PasswordHasher, SaltString, rand_core::OsRng};
use argon2::{Argon2, PasswordVerifier};
use chrono::{DateTime, Duration, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError};
use crate::{generate_token, token_hash};

pub struct AdminCredentialRepo;

impl AdminCredentialRepo {
    /// Seeds the credential from deployment configuration on first boot
    /// only (ADR-003). Returns `true` when the row was created, `false`
    /// when a credential already exists (the arguments are then ignored).
    pub async fn seed_if_empty(
        conn: &mut PgConnection,
        username: &str,
        password: &str,
    ) -> Result<bool> {
        let hash = hash_password(password)?;
        let res = sqlx::query!(
            r#"
            INSERT INTO admin_credential (id, username, password_hash)
            VALUES (true, $1, $2)
            ON CONFLICT (id) DO NOTHING
            "#,
            username,
            hash,
        )
        .execute(conn)
        .await?;
        Ok(res.rows_affected() == 1)
    }

    pub async fn exists(conn: &mut PgConnection) -> Result<bool> {
        let row = sqlx::query_scalar!(r#"SELECT EXISTS(SELECT 1 FROM admin_credential) AS "e!""#)
            .fetch_one(conn)
            .await?;
        Ok(row)
    }

    /// Verifies a login attempt against the single credential row. The
    /// operative brute-force control is the caller's login rate limit at
    /// the server boundary (DESIGN §6.3), backed by the memory-hard hash.
    pub async fn verify(conn: &mut PgConnection, username: &str, password: &str) -> Result<bool> {
        let row = sqlx::query!("SELECT username, password_hash FROM admin_credential")
            .fetch_optional(conn)
            .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        if row.username != username {
            return Ok(false);
        }
        let parsed = PasswordHash::new(&row.password_hash).map_err(|_| StorageError::Hash)?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    }

    pub async fn username(conn: &mut PgConnection) -> Result<String> {
        let row = sqlx::query_scalar!("SELECT username FROM admin_credential")
            .fetch_optional(conn)
            .await?
            .ok_or(StorageError::NotFound)?;
        Ok(row)
    }

    /// Rotates the password after verifying the current one (DESIGN §6.3;
    /// rotation is exclusively this path, never the env var — ADR-003).
    pub async fn change_password(
        conn: &mut PgConnection,
        current_password: &str,
        new_password: &str,
    ) -> Result<()> {
        let row = sqlx::query!("SELECT username, password_hash FROM admin_credential")
            .fetch_optional(&mut *conn)
            .await?
            .ok_or(StorageError::NotFound)?;
        let parsed = PasswordHash::new(&row.password_hash).map_err(|_| StorageError::Hash)?;
        if Argon2::default()
            .verify_password(current_password.as_bytes(), &parsed)
            .is_err()
        {
            return Err(StorageError::InvalidState(
                "current password does not match".into(),
            ));
        }
        let hash = hash_password(new_password)?;
        sqlx::query!(
            "UPDATE admin_credential SET password_hash = $1, updated_at = now()",
            hash,
        )
        .execute(conn)
        .await?;
        Ok(())
    }
}

fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|_| StorageError::Hash)?
        .to_string())
}

/// A live session as seen by the auth middleware.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

pub struct SessionRepo;

impl SessionRepo {
    /// Creates a session and returns the plaintext token for the cookie;
    /// only its hash is stored.
    pub async fn create(conn: &mut PgConnection, ttl: Duration) -> Result<String> {
        let token = generate_token();
        let hash = token_hash(&token);
        sqlx::query!(
            "INSERT INTO sessions (token_hash, expires_at) VALUES ($1, now() + $2)",
            &hash,
            sqlx::postgres::types::PgInterval::try_from(ttl.to_std().unwrap_or_default())
                .map_err(|e| StorageError::InvalidState(format!("bad session ttl: {e}")))?,
        )
        .execute(conn)
        .await?;
        Ok(token)
    }

    /// Resolves a cookie token to its live (unexpired, unrevoked) session.
    pub async fn validate(conn: &mut PgConnection, token: &str) -> Result<Option<Session>> {
        let hash = token_hash(token);
        let row = sqlx::query!(
            r#"
            SELECT id, created_at, expires_at
            FROM sessions
            WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()
            "#,
            &hash,
        )
        .fetch_optional(conn)
        .await?;
        Ok(row.map(|r| Session {
            id: r.id,
            created_at: r.created_at,
            expires_at: r.expires_at,
        }))
    }

    /// Revokes one session (logout). Takes effect immediately.
    pub async fn revoke(conn: &mut PgConnection, token: &str) -> Result<()> {
        let hash = token_hash(token);
        sqlx::query!(
            "UPDATE sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
            &hash,
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    /// Rotate-all on suspected compromise (DESIGN §6.3): revokes every
    /// live session, including the caller's. Returns the number revoked.
    pub async fn revoke_all(conn: &mut PgConnection) -> Result<u64> {
        let res = sqlx::query!("UPDATE sessions SET revoked_at = now() WHERE revoked_at IS NULL")
            .execute(conn)
            .await?;
        Ok(res.rows_affected())
    }

    /// Deletes expired/revoked rows (housekeeping; run by a worker).
    pub async fn sweep(conn: &mut PgConnection) -> Result<u64> {
        let res = sqlx::query!(
            "DELETE FROM sessions WHERE expires_at <= now() OR revoked_at IS NOT NULL",
        )
        .execute(conn)
        .await?;
        Ok(res.rows_affected())
    }
}
