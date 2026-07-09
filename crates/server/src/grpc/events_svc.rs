// SPDX-License-Identifier: AGPL-3.0-only

//! EventService: organizer event/occurrence management (authenticated)
//! and the public read paths. A recurrence-affecting write enqueues the
//! expansion job IN THE SAME TRANSACTION as the event write (DESIGN §8
//! transactional enqueue), so the occurrence cache can never silently
//! diverge from the rule.

use std::collections::BTreeMap;

use chrono::Utc;
use domain::{EventId, InstanceId, LinkOwner};
use sqlx::PgPool;
use storage::{EventRepo, InstanceOverride, InstanceRepo, LinkRepo};
use tonic::{Request, Response, Status};

use crate::authn::require_session;
use crate::convert;
use crate::error::{parse_id, sqlx_status, storage_status};
use crate::jobs::ExpandInput;
use crate::proto::events::v1 as pb;
use crate::proto::events::v1::event_service_server::EventService;
use crate::state::AppState;

pub struct EventsSvc {
    pub state: AppState,
}

fn enqueue_status(e: underway::job::Error) -> Status {
    tracing::error!(error = %e, "job enqueue failed");
    Status::internal("internal error")
}

fn validate_timezone(tz: &str) -> Result<(), Status> {
    tz.parse::<chrono_tz::Tz>()
        .map(|_| ())
        .map_err(|_| Status::invalid_argument("timezone must be an IANA zone name"))
}

struct EventFields {
    title: String,
    description: String,
    timezone: String,
    dtstart: chrono::DateTime<Utc>,
    dtend: chrono::DateTime<Utc>,
    recurrence: Option<domain::Recurrence>,
    location: domain::Location,
    federate: bool,
}

struct RawEventFields<'a> {
    title: &'a str,
    description: &'a str,
    timezone: &'a str,
    start: Option<&'a prost_types::Timestamp>,
    end: Option<&'a prost_types::Timestamp>,
    location: Option<&'a pb::Location>,
    recurrence: Option<&'a pb::Recurrence>,
    federate: Option<bool>,
}

fn validate_fields(raw: RawEventFields<'_>) -> Result<EventFields, Status> {
    if raw.title.trim().is_empty() {
        return Err(Status::invalid_argument("title is required"));
    }
    validate_timezone(raw.timezone)?;
    let dtstart = convert::from_ts("start", raw.start)?;
    let dtend = convert::from_ts("end", raw.end)?;
    if dtend < dtstart {
        return Err(Status::invalid_argument("end must not precede start"));
    }
    Ok(EventFields {
        title: raw.title.to_owned(),
        description: raw.description.to_owned(),
        timezone: raw.timezone.to_owned(),
        dtstart,
        dtend,
        recurrence: convert::recurrence_from(raw.recurrence)?,
        location: convert::location_from(raw.location),
        federate: raw.federate.unwrap_or(true),
    })
}

/// Loads the public links for a set of events in one round trip per
/// owner (small sets; the admin UI and public pages page by range).
async fn event_links(db: &PgPool, event_id: EventId) -> Result<Vec<pb::TicketLink>, Status> {
    let mut conn = db.acquire().await.map_err(sqlx_status)?;
    let links = LinkRepo::list_for_owner(&mut conn, LinkOwner::Event(event_id))
        .await
        .map_err(storage_status)?;
    Ok(links.iter().map(convert::link).collect())
}

async fn instance_links(
    db: &PgPool,
    instance_id: InstanceId,
) -> Result<Vec<pb::TicketLink>, Status> {
    let mut conn = db.acquire().await.map_err(sqlx_status)?;
    let links = LinkRepo::list_for_owner(&mut conn, LinkOwner::Instance(instance_id))
        .await
        .map_err(storage_status)?;
    Ok(links.iter().map(convert::link).collect())
}

#[tonic::async_trait]
impl EventService for EventsSvc {
    // --- Organizer (authenticated) -------------------------------------------

    async fn create_event(
        &self,
        request: Request<pb::CreateEventRequest>,
    ) -> Result<Response<pb::CreateEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let f = validate_fields(RawEventFields {
            title: &req.title,
            description: &req.description,
            timezone: &req.timezone,
            start: req.start.as_ref(),
            end: req.end.as_ref(),
            location: req.location.as_ref(),
            recurrence: req.recurrence.as_ref(),
            federate: req.federate,
        })?;
        let new = storage::NewEvent {
            title: f.title,
            description: f.description,
            timezone: f.timezone,
            dtstart: f.dtstart,
            dtend: f.dtend,
            recurrence: f.recurrence,
            location: f.location,
            federate: f.federate,
        };
        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let event = EventRepo::create(&mut tx, &new)
            .await
            .map_err(storage_status)?;
        self.state
            .jobs
            .expansion
            .enqueue_using(
                &mut *tx,
                &ExpandInput {
                    event_id: Some(event.id.0),
                },
            )
            .await
            .map_err(enqueue_status)?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::CreateEventResponse {
            event: Some(convert::event(&event)),
        }))
    }

    async fn get_event(
        &self,
        request: Request<pb::GetEventRequest>,
    ) -> Result<Response<pb::GetEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: EventId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let event = EventRepo::get(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::GetEventResponse {
            event: Some(convert::event(&event)),
        }))
    }

    async fn list_events(
        &self,
        request: Request<pb::ListEventsRequest>,
    ) -> Result<Response<pb::ListEventsResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let from = convert::from_opt_ts("from", req.from.as_ref())?;
        let until = convert::from_opt_ts("until", req.until.as_ref())?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let events = match (from, until) {
            (Some(from), Some(until)) => EventRepo::list_range(&mut conn, from, until).await,
            _ => EventRepo::list(&mut conn).await,
        }
        .map_err(storage_status)?;
        Ok(Response::new(pb::ListEventsResponse {
            events: events.iter().map(convert::event).collect(),
        }))
    }

    async fn update_event(
        &self,
        request: Request<pb::UpdateEventRequest>,
    ) -> Result<Response<pb::UpdateEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let id: EventId = parse_id("id", &req.id)?;
        let f = validate_fields(RawEventFields {
            title: &req.title,
            description: &req.description,
            timezone: &req.timezone,
            start: req.start.as_ref(),
            end: req.end.as_ref(),
            location: req.location.as_ref(),
            recurrence: req.recurrence.as_ref(),
            federate: req.federate,
        })?;

        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let existing = EventRepo::get(&mut tx, id).await.map_err(storage_status)?;
        // Mirrors are read-only until adopted (PRD §6.3).
        if existing.ownership == domain::EventOwnership::Mirror {
            return Err(Status::failed_precondition(
                "this event mirrors a calendar source; adopt it to edit",
            ));
        }
        let update = storage::EventUpdate {
            title: f.title,
            description: f.description,
            timezone: f.timezone,
            dtstart: f.dtstart,
            dtend: f.dtend,
            recurrence: f.recurrence,
            location: f.location,
            federate: f.federate,
        };
        let event = EventRepo::update(&mut tx, id, &update)
            .await
            .map_err(storage_status)?;
        self.state
            .jobs
            .expansion
            .enqueue_using(
                &mut *tx,
                &ExpandInput {
                    event_id: Some(id.0),
                },
            )
            .await
            .map_err(enqueue_status)?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::UpdateEventResponse {
            event: Some(convert::event(&event)),
        }))
    }

    async fn cancel_event(
        &self,
        request: Request<pb::CancelEventRequest>,
    ) -> Result<Response<pb::CancelEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: EventId = parse_id("id", &request.into_inner().id)?;
        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let event = EventRepo::cancel(&mut tx, id)
            .await
            .map_err(storage_status)?;
        InstanceRepo::cancel_all_for_event(&mut tx, id)
            .await
            .map_err(storage_status)?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::CancelEventResponse {
            event: Some(convert::event(&event)),
        }))
    }

    async fn delete_event(
        &self,
        request: Request<pb::DeleteEventRequest>,
    ) -> Result<Response<pb::DeleteEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: EventId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        EventRepo::delete(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::DeleteEventResponse {}))
    }

    async fn adopt_event(
        &self,
        request: Request<pb::AdoptEventRequest>,
    ) -> Result<Response<pb::AdoptEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: EventId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let event = EventRepo::adopt(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::AdoptEventResponse {
            event: Some(convert::event(&event)),
        }))
    }

    async fn list_instances(
        &self,
        request: Request<pb::ListInstancesRequest>,
    ) -> Result<Response<pb::ListInstancesResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let from = convert::from_ts("from", req.from.as_ref())?;
        let until = convert::from_ts("until", req.until.as_ref())?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instances = match &req.event_id {
            Some(eid) => {
                let event_id: EventId = parse_id("event_id", eid)?;
                InstanceRepo::list_for_event(&mut conn, event_id)
                    .await
                    .map_err(storage_status)?
                    .into_iter()
                    .filter(|i| i.start >= from && i.start < until)
                    .collect()
            }
            None => InstanceRepo::list_range(&mut conn, from, until)
                .await
                .map_err(storage_status)?,
        };
        Ok(Response::new(pb::ListInstancesResponse {
            instances: instances.iter().map(convert::instance).collect(),
        }))
    }

    async fn get_instance(
        &self,
        request: Request<pb::GetInstanceRequest>,
    ) -> Result<Response<pb::GetInstanceResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: InstanceId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instance = InstanceRepo::get(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::GetInstanceResponse {
            instance: Some(convert::instance(&instance)),
        }))
    }

    async fn cancel_instance(
        &self,
        request: Request<pb::CancelInstanceRequest>,
    ) -> Result<Response<pb::CancelInstanceResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: InstanceId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instance = InstanceRepo::cancel(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::CancelInstanceResponse {
            instance: Some(convert::instance(&instance)),
        }))
    }

    async fn override_instance(
        &self,
        request: Request<pb::OverrideInstanceRequest>,
    ) -> Result<Response<pb::OverrideInstanceResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let id: InstanceId = parse_id("id", &req.id)?;
        let patch = InstanceOverride {
            start: convert::from_opt_ts("start", req.start.as_ref())?,
            end: convert::from_opt_ts("end", req.end.as_ref())?,
            title_override: req
                .title_override
                .clone()
                .map(|t| if t.is_empty() { None } else { Some(t) }),
            description_override: req
                .description_override
                .clone()
                .map(|d| if d.is_empty() { None } else { Some(d) }),
        };
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instance = InstanceRepo::override_instance(&mut conn, id, &patch)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::OverrideInstanceResponse {
            instance: Some(convert::instance(&instance)),
        }))
    }

    async fn reset_instance_override(
        &self,
        request: Request<pb::ResetInstanceOverrideRequest>,
    ) -> Result<Response<pb::ResetInstanceOverrideResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: InstanceId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instance = InstanceRepo::get(&mut conn, id)
            .await
            .map_err(storage_status)?;
        let event = EventRepo::get(&mut conn, instance.event_id)
            .await
            .map_err(storage_status)?;

        // Rule-computed times for this occurrence's identity anchor under
        // the CURRENT rule (DESIGN §5: reset returns it to rule control).
        let horizon = self.state.cfg.feed_window.horizon(Utc::now());
        let occurrences =
            recurrence::expand(&event, horizon).map_err(crate::error::recurrence_status)?;
        let (start, end) = occurrences
            .iter()
            .find(|o| o.start == instance.original_start)
            .map(|o| (o.start, o.end))
            .unwrap_or((
                instance.original_start,
                instance.original_start + (event.dtend - event.dtstart),
            ));
        let instance = InstanceRepo::reset_override(&mut conn, id, start, end)
            .await
            .map_err(storage_status)?;
        drop(conn);

        // Reconcile: if the rule no longer produces this night, the next
        // regeneration pass marks it cancelled rather than leaving a
        // phantom scheduled row.
        self.state
            .jobs
            .expansion
            .enqueue(&ExpandInput {
                event_id: Some(event.id.0),
            })
            .await
            .map_err(enqueue_status)?;
        Ok(Response::new(pb::ResetInstanceOverrideResponse {
            instance: Some(convert::instance(&instance)),
        }))
    }

    // --- Public (unauthenticated) ---------------------------------------------

    async fn get_public_event(
        &self,
        request: Request<pb::GetPublicEventRequest>,
    ) -> Result<Response<pb::GetPublicEventResponse>, Status> {
        let id: EventId = parse_id("id", &request.into_inner().id)?;
        let event = {
            let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
            EventRepo::get(&mut conn, id)
                .await
                .map_err(storage_status)?
        };
        let links = event_links(&self.state.db, id).await?;
        Ok(Response::new(pb::GetPublicEventResponse {
            event: Some(convert::public_event(&event, links)),
        }))
    }

    async fn list_public_events(
        &self,
        request: Request<pb::ListPublicEventsRequest>,
    ) -> Result<Response<pb::ListPublicEventsResponse>, Status> {
        let req = request.into_inner();
        let now = Utc::now();
        let from = convert::from_opt_ts("from", req.from.as_ref())?.unwrap_or(now);
        let until = convert::from_opt_ts("until", req.until.as_ref())?
            .unwrap_or_else(|| self.state.cfg.feed_window.horizon(now));

        // Events surface publicly through their materialized occurrences
        // (the horizon guarantees anything in the feed window is there).
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instances = InstanceRepo::list_range(&mut conn, from, until)
            .await
            .map_err(storage_status)?;
        let mut event_ids: Vec<EventId> = Vec::new();
        for i in &instances {
            if !event_ids.contains(&i.event_id) {
                event_ids.push(i.event_id);
            }
        }
        let mut events = Vec::with_capacity(event_ids.len());
        for id in event_ids {
            let event = EventRepo::get(&mut conn, id)
                .await
                .map_err(storage_status)?;
            let links = LinkRepo::list_for_owner(&mut conn, LinkOwner::Event(id))
                .await
                .map_err(storage_status)?;
            events.push(convert::public_event(
                &event,
                links.iter().map(convert::link).collect(),
            ));
        }
        Ok(Response::new(pb::ListPublicEventsResponse { events }))
    }

    async fn get_public_instance(
        &self,
        request: Request<pb::GetPublicInstanceRequest>,
    ) -> Result<Response<pb::GetPublicInstanceResponse>, Status> {
        let id: InstanceId = parse_id("id", &request.into_inner().id)?;
        let (instance, event) = {
            let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
            let instance = InstanceRepo::get(&mut conn, id)
                .await
                .map_err(storage_status)?;
            let event = EventRepo::get(&mut conn, instance.event_id)
                .await
                .map_err(storage_status)?;
            (instance, event)
        };
        let ilinks = instance_links(&self.state.db, id).await?;
        let elinks = event_links(&self.state.db, event.id).await?;
        Ok(Response::new(pb::GetPublicInstanceResponse {
            instance: Some(convert::public_instance(&instance, &event, ilinks)),
            event: Some(convert::public_event(&event, elinks)),
        }))
    }

    async fn list_public_instances(
        &self,
        request: Request<pb::ListPublicInstancesRequest>,
    ) -> Result<Response<pb::ListPublicInstancesResponse>, Status> {
        let req = request.into_inner();
        let now = Utc::now();
        let from = convert::from_opt_ts("from", req.from.as_ref())?.unwrap_or(now);
        let until = convert::from_opt_ts("until", req.until.as_ref())?
            .unwrap_or_else(|| self.state.cfg.feed_window.horizon(now));

        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let instances = match &req.event_id {
            Some(eid) => {
                let event_id: EventId = parse_id("event_id", eid)?;
                InstanceRepo::list_for_event(&mut conn, event_id)
                    .await
                    .map_err(storage_status)?
                    .into_iter()
                    .filter(|i| i.start >= from && i.start < until)
                    .collect()
            }
            None => InstanceRepo::list_range(&mut conn, from, until)
                .await
                .map_err(storage_status)?,
        };

        // Parent events, fetched once each for override fallback text.
        let mut parents: BTreeMap<EventId, domain::Event> = BTreeMap::new();
        let mut out = Vec::with_capacity(instances.len());
        for i in &instances {
            if let std::collections::btree_map::Entry::Vacant(slot) = parents.entry(i.event_id) {
                let e = EventRepo::get(&mut conn, i.event_id)
                    .await
                    .map_err(storage_status)?;
                slot.insert(e);
            }
            let parent = &parents[&i.event_id];
            let links = LinkRepo::list_for_owner(&mut conn, LinkOwner::Instance(i.id))
                .await
                .map_err(storage_status)?;
            out.push(convert::public_instance(
                i,
                parent,
                links.iter().map(convert::link).collect(),
            ));
        }
        Ok(Response::new(pb::ListPublicInstancesResponse {
            instances: out,
        }))
    }
}
