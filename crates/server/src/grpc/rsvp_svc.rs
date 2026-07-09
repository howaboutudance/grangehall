// SPDX-License-Identifier: AGPL-3.0-only

//! RsvpService: the two-path privacy split (DESIGN §6.2).
//!
//! * `get_public_attendance` — unauthenticated; returns proto types with
//!   no contact fields (guardrail 4) and only CONFIRMED rows.
//! * `list_attendee_contacts` — the ONLY read surface with contact data;
//!   gated by `require_session`.
//! * Guest writes are capability-gated by single-use magic-link tokens;
//!   RSVP creation is rate-limited (DESIGN §6.4) and enqueues its
//!   confirmation email IN THE SAME TRANSACTION (acceptance §5.9).

use domain::{
    Attendee, ConsentAction, ConsentChannel, InstanceId, InstanceStatus, MagicLinkPurpose,
};
use sqlx::PgConnection;
use storage::{AttendeeRepo, ConsentRepo, EventRepo, InstanceRepo, MagicLinkRepo, NewAttendee};
use tonic::{Request, Response, Status};

use crate::authn::require_session;
use crate::convert;
use crate::error::{parse_id, sqlx_status, storage_status};
use crate::jobs::{EDIT_LINK_TTL_DAYS, EmailInput};
use crate::proto::events::v1 as pb;
use crate::proto::events::v1::rsvp_service_server::RsvpService;
use crate::ratelimit::client_key;
use crate::state::AppState;

pub struct RsvpSvc {
    pub state: AppState,
}

fn enqueue_status(e: underway::job::Error) -> Status {
    tracing::error!(error = %e, "job enqueue failed");
    Status::internal("internal error")
}

/// A token that resolves to nothing must be indistinguishable from one
/// that never existed (no enumeration of used/expired links).
fn token_status(e: storage::StorageError) -> Status {
    match e {
        storage::StorageError::NotFound => {
            Status::not_found("this link is invalid, already used, or expired")
        }
        other => storage_status(other),
    }
}

fn validate_email(email: &str) -> Result<(), Status> {
    let ok = email.len() <= 254
        && email
            .split_once('@')
            .is_some_and(|(local, host)| !local.is_empty() && host.contains('.'));
    if ok {
        Ok(())
    } else {
        Err(Status::invalid_argument("a valid email is required"))
    }
}

/// Loads the display context for a SelfRsvp (event title + start).
async fn self_rsvp_view(
    conn: &mut PgConnection,
    attendee: &Attendee,
) -> Result<pb::SelfRsvp, Status> {
    let instance = InstanceRepo::get(conn, attendee.instance_id)
        .await
        .map_err(storage_status)?;
    let event = EventRepo::get(conn, instance.event_id)
        .await
        .map_err(storage_status)?;
    let title = instance
        .title_override
        .clone()
        .unwrap_or_else(|| event.title.clone());
    Ok(convert::self_rsvp(attendee, &title, instance.start))
}

#[tonic::async_trait]
impl RsvpService for RsvpSvc {
    // --- Guest (unauthenticated, rate-limited) --------------------------------

    async fn create_rsvp(
        &self,
        request: Request<pb::CreateRsvpRequest>,
    ) -> Result<Response<pb::CreateRsvpResponse>, Status> {
        let key = client_key(request.metadata());
        if !self.state.rsvp_limiter.allow(&key) {
            return Err(Status::resource_exhausted(
                "too many RSVP attempts; try again later",
            ));
        }
        let req = request.into_inner();
        let instance_id: InstanceId = parse_id("instance_id", &req.instance_id)?;
        if req.alias.trim().is_empty() {
            return Err(Status::invalid_argument("alias is required"));
        }
        if req.alias.len() > 80 {
            return Err(Status::invalid_argument("alias is too long"));
        }
        validate_email(&req.email)?;
        let status = convert::rsvp_status_from(req.status, "status")?;
        let phone = req
            .phone
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty());

        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let instance = InstanceRepo::get(&mut tx, instance_id)
            .await
            .map_err(storage_status)?;
        if instance.status == InstanceStatus::Cancelled {
            return Err(Status::failed_precondition(
                "this occurrence has been cancelled",
            ));
        }

        let attendee = AttendeeRepo::create(
            &mut tx,
            &NewAttendee {
                instance_id,
                alias: req.alias.trim().to_owned(),
                email: req.email.trim().to_owned(),
                phone: phone.map(str::to_owned),
                status,
                email_notifications_opt_in: req.email_notifications_opt_in,
                sms_notifications_opt_in: req.sms_notifications_opt_in,
            },
        )
        .await
        .map_err(storage_status)?;

        // Affirmative opt-ins land in the append-only ledger with the
        // contact value at the moment of consent (PRD §6.7, ADR-002).
        if req.email_notifications_opt_in {
            ConsentRepo::append(
                &mut tx,
                attendee.id,
                ConsentChannel::Email,
                ConsentAction::OptIn,
                &attendee.email,
                "rsvp_form",
            )
            .await
            .map_err(storage_status)?;
        }
        if req.sms_notifications_opt_in
            && let Some(phone) = &attendee.phone
        {
            ConsentRepo::append(
                &mut tx,
                attendee.id,
                ConsentChannel::Sms,
                ConsentAction::OptIn,
                phone,
                "rsvp_form",
            )
            .await
            .map_err(storage_status)?;
        }

        // Transactional enqueue (DESIGN §8): the RSVP row and its
        // confirmation email commit or roll back together.
        self.state
            .jobs
            .email
            .enqueue_using(
                &mut *tx,
                &EmailInput::Confirmation {
                    attendee_id: attendee.id.0,
                },
            )
            .await
            .map_err(enqueue_status)?;
        tx.commit().await.map_err(sqlx_status)?;

        Ok(Response::new(pb::CreateRsvpResponse {
            rsvp_id: attendee.id.to_string(),
            state: convert::rsvp_state(attendee.state) as i32,
        }))
    }

    async fn confirm_rsvp(
        &self,
        request: Request<pb::ConfirmRsvpRequest>,
    ) -> Result<Response<pb::ConfirmRsvpResponse>, Status> {
        let req = request.into_inner();
        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let link = MagicLinkRepo::consume(&mut tx, &req.token, MagicLinkPurpose::ConfirmEmail)
            .await
            .map_err(token_status)?;
        let attendee = AttendeeRepo::confirm(&mut tx, link.attendee_id)
            .await
            .map_err(storage_status)?;
        // A fresh single-use capability for self-service edits.
        let edit_token = MagicLinkRepo::issue(
            &mut tx,
            attendee.id,
            MagicLinkPurpose::EditRsvp,
            chrono::Duration::days(EDIT_LINK_TTL_DAYS),
        )
        .await
        .map_err(storage_status)?;
        let rsvp = self_rsvp_view(&mut tx, &attendee).await?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::ConfirmRsvpResponse {
            rsvp: Some(rsvp),
            edit_token,
        }))
    }

    async fn get_self_rsvp(
        &self,
        request: Request<pb::GetSelfRsvpRequest>,
    ) -> Result<Response<pb::GetSelfRsvpResponse>, Status> {
        let req = request.into_inner();
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let link = MagicLinkRepo::lookup(&mut conn, &req.token, MagicLinkPurpose::EditRsvp)
            .await
            .map_err(token_status)?;
        let attendee = AttendeeRepo::get(&mut conn, link.attendee_id)
            .await
            .map_err(storage_status)?;
        let rsvp = self_rsvp_view(&mut conn, &attendee).await?;
        Ok(Response::new(pb::GetSelfRsvpResponse { rsvp: Some(rsvp) }))
    }

    async fn update_self_rsvp(
        &self,
        request: Request<pb::UpdateSelfRsvpRequest>,
    ) -> Result<Response<pb::UpdateSelfRsvpResponse>, Status> {
        let req = request.into_inner();
        let status = req
            .status
            .map(|s| convert::rsvp_status_from(s, "status"))
            .transpose()?;
        if let Some(alias) = &req.alias
            && (alias.trim().is_empty() || alias.len() > 80)
        {
            return Err(Status::invalid_argument("alias must be 1–80 characters"));
        }

        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let link = MagicLinkRepo::consume(&mut tx, &req.token, MagicLinkPurpose::EditRsvp)
            .await
            .map_err(token_status)?;
        let before = AttendeeRepo::get(&mut tx, link.attendee_id)
            .await
            .map_err(storage_status)?;

        let update = storage::SelfUpdate {
            alias: req.alias.as_deref().map(str::trim).map(str::to_owned),
            status,
            // Empty string clears the optional phone (proto contract).
            phone: req
                .phone
                .map(|p| Some(p.trim().to_owned()).filter(|p| !p.is_empty())),
            email_notifications_opt_in: req.email_notifications_opt_in,
            sms_notifications_opt_in: req.sms_notifications_opt_in,
        };
        let attendee = AttendeeRepo::self_update(&mut tx, before.id, &update)
            .await
            .map_err(storage_status)?;

        // Consent transitions are ledgered, both directions (PRD §6.7).
        if attendee.email_notifications_opt_in != before.email_notifications_opt_in {
            ConsentRepo::append(
                &mut tx,
                attendee.id,
                ConsentChannel::Email,
                if attendee.email_notifications_opt_in {
                    ConsentAction::OptIn
                } else {
                    ConsentAction::OptOut
                },
                &attendee.email,
                "self_edit",
            )
            .await
            .map_err(storage_status)?;
        }
        if attendee.sms_notifications_opt_in != before.sms_notifications_opt_in {
            let phone = attendee.phone.clone().or(before.phone.clone());
            if let Some(phone) = phone {
                ConsentRepo::append(
                    &mut tx,
                    attendee.id,
                    ConsentChannel::Sms,
                    if attendee.sms_notifications_opt_in {
                        ConsentAction::OptIn
                    } else {
                        ConsentAction::OptOut
                    },
                    &phone,
                    "self_edit",
                )
                .await
                .map_err(storage_status)?;
            }
        }

        // Tokens are single-use; the mutation hands back a fresh one.
        let edit_token = MagicLinkRepo::issue(
            &mut tx,
            attendee.id,
            MagicLinkPurpose::EditRsvp,
            chrono::Duration::days(EDIT_LINK_TTL_DAYS),
        )
        .await
        .map_err(storage_status)?;
        let rsvp = self_rsvp_view(&mut tx, &attendee).await?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::UpdateSelfRsvpResponse {
            rsvp: Some(rsvp),
            edit_token,
        }))
    }

    async fn cancel_self_rsvp(
        &self,
        request: Request<pb::CancelSelfRsvpRequest>,
    ) -> Result<Response<pb::CancelSelfRsvpResponse>, Status> {
        let req = request.into_inner();
        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let link = MagicLinkRepo::consume(&mut tx, &req.token, MagicLinkPurpose::EditRsvp)
            .await
            .map_err(token_status)?;
        // The RSVP row goes; its consent-ledger entries remain (ADR-002).
        AttendeeRepo::delete(&mut tx, link.attendee_id)
            .await
            .map_err(storage_status)?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::CancelSelfRsvpResponse {}))
    }

    // --- Public attendance (structurally contactless) --------------------------

    async fn get_public_attendance(
        &self,
        request: Request<pb::GetPublicAttendanceRequest>,
    ) -> Result<Response<pb::GetPublicAttendanceResponse>, Status> {
        let instance_id: InstanceId = parse_id("instance_id", &request.into_inner().instance_id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let (attendees, counts) = AttendeeRepo::public_attendance(&mut conn, instance_id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::GetPublicAttendanceResponse {
            attendees: attendees
                .iter()
                .map(|a| pb::PublicAttendee {
                    alias: a.alias.clone(),
                    status: convert::rsvp_status(a.status) as i32,
                })
                .collect(),
            going_count: counts.going,
            maybe_count: counts.maybe,
            waitlisted_count: counts.waitlisted,
        }))
    }

    // --- Organizer (authenticated) ----------------------------------------------

    async fn list_attendee_contacts(
        &self,
        request: Request<pb::ListAttendeeContactsRequest>,
    ) -> Result<Response<pb::ListAttendeeContactsResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let instance_id: InstanceId = parse_id("instance_id", &request.into_inner().instance_id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let attendees = AttendeeRepo::list_contacts(&mut conn, instance_id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::ListAttendeeContactsResponse {
            attendees: attendees.iter().map(convert::attendee_contact).collect(),
        }))
    }
}
