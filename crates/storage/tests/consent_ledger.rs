// SPDX-License-Identifier: AGPL-3.0-only

//! Consent-ledger integration tests (guardrail 7, ADR-002): append-only
//! is enforced by the database, and ledger entries survive attendee
//! deletion.

use domain::{ConsentAction, ConsentChannel, RsvpStatus};
use sqlx::PgPool;
use storage::{AttendeeRepo, ConsentRepo, NewAttendee};

mod util;
use util::single_instance;

#[sqlx::test]
async fn append_and_read(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(
        &mut conn,
        &NewAttendee {
            instance_id: instance,
            alias: "ana".into(),
            email: "ana@example.org".into(),
            phone: None,
            status: RsvpStatus::Going,
            email_notifications_opt_in: true,
            sms_notifications_opt_in: false,
        },
    )
    .await
    .unwrap();

    ConsentRepo::append(
        &mut conn,
        att.id,
        ConsentChannel::Email,
        ConsentAction::OptIn,
        "ana@example.org",
        "rsvp_form",
    )
    .await
    .unwrap();
    ConsentRepo::append(
        &mut conn,
        att.id,
        ConsentChannel::Email,
        ConsentAction::OptOut,
        "ana@example.org",
        "self_edit",
    )
    .await
    .unwrap();

    let ledger = ConsentRepo::list_for_attendee(&mut conn, att.id)
        .await
        .unwrap();
    assert_eq!(ledger.len(), 2);
    assert_eq!(ledger[0].action, ConsentAction::OptIn);
    assert_eq!(ledger[1].action, ConsentAction::OptOut);
    assert!(ledger[0].occurred_at <= ledger[1].occurred_at);
}

#[sqlx::test]
async fn database_rejects_update_and_delete(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(
        &mut conn,
        &NewAttendee {
            instance_id: instance,
            alias: "bo".into(),
            email: "bo@example.org".into(),
            phone: None,
            status: RsvpStatus::Going,
            email_notifications_opt_in: false,
            sms_notifications_opt_in: false,
        },
    )
    .await
    .unwrap();
    ConsentRepo::append(
        &mut conn,
        att.id,
        ConsentChannel::Sms,
        ConsentAction::OptIn,
        "+15550100",
        "rsvp_form",
    )
    .await
    .unwrap();

    // No UPDATE path exists, ever — including raw SQL (guardrail 7).
    let update = sqlx::query("UPDATE consent_ledger SET action = 'opt_out'")
        .execute(&mut *conn)
        .await;
    assert!(update.is_err(), "UPDATE must be rejected by trigger");
    let delete = sqlx::query("DELETE FROM consent_ledger")
        .execute(&mut *conn)
        .await;
    assert!(delete.is_err(), "DELETE must be rejected by trigger");
    let truncate = sqlx::query("TRUNCATE consent_ledger")
        .execute(&mut *conn)
        .await;
    assert!(truncate.is_err(), "TRUNCATE must be rejected by trigger");
}

#[sqlx::test]
async fn ledger_survives_attendee_deletion(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let instance = single_instance(&mut conn).await;
    let att = AttendeeRepo::create(
        &mut conn,
        &NewAttendee {
            instance_id: instance,
            alias: "cy".into(),
            email: "cy@example.org".into(),
            phone: None,
            status: RsvpStatus::Going,
            email_notifications_opt_in: true,
            sms_notifications_opt_in: false,
        },
    )
    .await
    .unwrap();
    ConsentRepo::append(
        &mut conn,
        att.id,
        ConsentChannel::Email,
        ConsentAction::OptIn,
        "cy@example.org",
        "rsvp_form",
    )
    .await
    .unwrap();

    // Self-cancel deletes the RSVP row; the compliance record must remain
    // (ADR-002: no FK, contact value captured in the row).
    AttendeeRepo::delete(&mut conn, att.id).await.unwrap();
    let ledger = ConsentRepo::list_for_attendee(&mut conn, att.id)
        .await
        .unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].contact_value, "cy@example.org");
}
