// SPDX-License-Identifier: AGPL-3.0-only

//! Auth integration tests (DESIGN §6.3, acceptance §5.6): argon2id at
//! rest, first-boot-only seeding (ADR-003), and server-side revocable
//! sessions.

use chrono::Duration;
use sqlx::PgPool;
use storage::{AdminCredentialRepo, SessionRepo, StorageError};

#[sqlx::test]
async fn seed_is_first_boot_only_and_argon2id_at_rest(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();

    assert!(!AdminCredentialRepo::exists(&mut conn).await.unwrap());
    assert!(
        AdminCredentialRepo::seed_if_empty(&mut conn, "admin", "hunter2")
            .await
            .unwrap()
    );
    // Second seed is ignored (ADR-003: a stale manifest cannot revert a
    // rotated password).
    assert!(
        !AdminCredentialRepo::seed_if_empty(&mut conn, "other", "changed")
            .await
            .unwrap()
    );
    assert_eq!(
        AdminCredentialRepo::username(&mut conn).await.unwrap(),
        "admin"
    );

    // At rest: an argon2id PHC string, never the password.
    let hash: String = sqlx::query_scalar!("SELECT password_hash FROM admin_credential")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$"), "hash was: {hash}");
    assert!(!hash.contains("hunter2"));

    assert!(
        AdminCredentialRepo::verify(&mut conn, "admin", "hunter2")
            .await
            .unwrap()
    );
    assert!(
        !AdminCredentialRepo::verify(&mut conn, "admin", "wrong")
            .await
            .unwrap()
    );
    assert!(
        !AdminCredentialRepo::verify(&mut conn, "other", "hunter2")
            .await
            .unwrap()
    );
}

#[sqlx::test]
async fn change_password_requires_current(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    AdminCredentialRepo::seed_if_empty(&mut conn, "admin", "old-password")
        .await
        .unwrap();

    assert!(matches!(
        AdminCredentialRepo::change_password(&mut conn, "wrong", "new-password").await,
        Err(StorageError::InvalidState(_))
    ));
    AdminCredentialRepo::change_password(&mut conn, "old-password", "new-password")
        .await
        .unwrap();
    assert!(
        !AdminCredentialRepo::verify(&mut conn, "admin", "old-password")
            .await
            .unwrap()
    );
    assert!(
        AdminCredentialRepo::verify(&mut conn, "admin", "new-password")
            .await
            .unwrap()
    );
}

#[sqlx::test]
async fn sessions_validate_revoke_and_revoke_all(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();

    let a = SessionRepo::create(&mut conn, Duration::hours(12))
        .await
        .unwrap();
    let b = SessionRepo::create(&mut conn, Duration::hours(12))
        .await
        .unwrap();

    // Tokens are hashed at rest.
    let stored: Vec<Vec<u8>> = sqlx::query_scalar!("SELECT token_hash FROM sessions")
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    assert!(
        stored
            .iter()
            .all(|h| h != a.as_bytes() && h != b.as_bytes())
    );

    assert!(
        SessionRepo::validate(&mut conn, &a)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        SessionRepo::validate(&mut conn, "forged")
            .await
            .unwrap()
            .is_none()
    );

    // Logout revokes immediately (DESIGN §6.3).
    SessionRepo::revoke(&mut conn, &a).await.unwrap();
    assert!(
        SessionRepo::validate(&mut conn, &a)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        SessionRepo::validate(&mut conn, &b)
            .await
            .unwrap()
            .is_some()
    );

    // Rotate-all kills every live session.
    let n = SessionRepo::revoke_all(&mut conn).await.unwrap();
    assert_eq!(n, 1);
    assert!(
        SessionRepo::validate(&mut conn, &b)
            .await
            .unwrap()
            .is_none()
    );

    let swept = SessionRepo::sweep(&mut conn).await.unwrap();
    assert_eq!(swept, 2);
}

#[sqlx::test]
async fn expired_session_is_invalid(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let token = SessionRepo::create(&mut conn, Duration::zero())
        .await
        .unwrap();
    assert!(
        SessionRepo::validate(&mut conn, &token)
            .await
            .unwrap()
            .is_none()
    );
}
