// SPDX-License-Identifier: AGPL-3.0-only

//! Domain ⇄ proto conversion. Lives at the edge (the domain crate never
//! sees proto types). The public projections (`PublicEvent`,
//! `PublicInstance`) are built ONLY here and carry no contact data —
//! their proto types have no such fields to fill (guardrail 4).

use chrono::{DateTime, TimeZone, Utc};
use tonic::Status;

use crate::proto::events::v1 as pb;

pub fn ts(dt: DateTime<Utc>) -> prost_types::Timestamp {
    prost_types::Timestamp {
        seconds: dt.timestamp(),
        nanos: dt.timestamp_subsec_nanos() as i32,
    }
}

pub fn opt_ts(dt: Option<DateTime<Utc>>) -> Option<prost_types::Timestamp> {
    dt.map(ts)
}

pub fn from_ts(field: &str, t: Option<&prost_types::Timestamp>) -> Result<DateTime<Utc>, Status> {
    let t = t.ok_or_else(|| Status::invalid_argument(format!("{field} is required")))?;
    Utc.timestamp_opt(t.seconds, t.nanos.max(0) as u32)
        .single()
        .ok_or_else(|| Status::invalid_argument(format!("{field} is out of range")))
}

pub fn from_opt_ts(
    field: &str,
    t: Option<&prost_types::Timestamp>,
) -> Result<Option<DateTime<Utc>>, Status> {
    t.map(|t| from_ts(field, Some(t))).transpose()
}

// --- Enums -------------------------------------------------------------------

pub fn event_status(s: domain::EventStatus) -> pb::EventStatus {
    match s {
        domain::EventStatus::Scheduled => pb::EventStatus::Scheduled,
        domain::EventStatus::Cancelled => pb::EventStatus::Cancelled,
    }
}

pub fn instance_status(s: domain::InstanceStatus) -> pb::InstanceStatus {
    match s {
        domain::InstanceStatus::Scheduled => pb::InstanceStatus::Scheduled,
        domain::InstanceStatus::Cancelled => pb::InstanceStatus::Cancelled,
    }
}

pub fn rsvp_status(s: domain::RsvpStatus) -> pb::RsvpStatus {
    match s {
        domain::RsvpStatus::Going => pb::RsvpStatus::Going,
        domain::RsvpStatus::Maybe => pb::RsvpStatus::Maybe,
        domain::RsvpStatus::NotGoing => pb::RsvpStatus::NotGoing,
        domain::RsvpStatus::Waitlisted => pb::RsvpStatus::Waitlisted,
    }
}

pub fn rsvp_status_from(v: i32, field: &str) -> Result<domain::RsvpStatus, Status> {
    match pb::RsvpStatus::try_from(v) {
        Ok(pb::RsvpStatus::Going) => Ok(domain::RsvpStatus::Going),
        Ok(pb::RsvpStatus::Maybe) => Ok(domain::RsvpStatus::Maybe),
        Ok(pb::RsvpStatus::NotGoing) => Ok(domain::RsvpStatus::NotGoing),
        Ok(pb::RsvpStatus::Waitlisted) => Ok(domain::RsvpStatus::Waitlisted),
        _ => Err(Status::invalid_argument(format!("{field} is required"))),
    }
}

pub fn rsvp_state(s: domain::RsvpState) -> pb::RsvpState {
    match s {
        domain::RsvpState::Pending => pb::RsvpState::Pending,
        domain::RsvpState::Confirmed => pb::RsvpState::Confirmed,
    }
}

pub fn link_kind(k: domain::LinkKind) -> pb::LinkKind {
    match k {
        domain::LinkKind::Presale => pb::LinkKind::Presale,
        domain::LinkKind::Door => pb::LinkKind::Door,
        domain::LinkKind::General => pb::LinkKind::General,
        domain::LinkKind::Album => pb::LinkKind::Album,
        domain::LinkKind::Stream => pb::LinkKind::Stream,
        domain::LinkKind::Other => pb::LinkKind::Other,
    }
}

pub fn link_kind_from(v: i32) -> domain::LinkKind {
    match pb::LinkKind::try_from(v) {
        Ok(pb::LinkKind::Presale) => domain::LinkKind::Presale,
        Ok(pb::LinkKind::Door) => domain::LinkKind::Door,
        Ok(pb::LinkKind::General) => domain::LinkKind::General,
        Ok(pb::LinkKind::Album) => domain::LinkKind::Album,
        Ok(pb::LinkKind::Stream) => domain::LinkKind::Stream,
        _ => domain::LinkKind::Other,
    }
}

pub fn sync_status(s: domain::SyncStatus) -> pb::SyncStatus {
    match s {
        domain::SyncStatus::Never => pb::SyncStatus::Never,
        domain::SyncStatus::Ok => pb::SyncStatus::Ok,
        domain::SyncStatus::Error => pb::SyncStatus::Error,
    }
}

// --- Entities ----------------------------------------------------------------

pub fn location(l: &domain::Location) -> pb::Location {
    pb::Location {
        name: l.name.clone(),
        address: l.address.clone(),
        latitude: l.latitude,
        longitude: l.longitude,
    }
}

pub fn location_from(l: Option<&pb::Location>) -> domain::Location {
    match l {
        Some(l) => domain::Location {
            name: l.name.clone(),
            address: l.address.clone(),
            latitude: l.latitude,
            longitude: l.longitude,
        },
        None => domain::Location::default(),
    }
}

pub fn recurrence(r: &domain::Recurrence) -> pb::Recurrence {
    pb::Recurrence {
        rrule: r.rrule.clone(),
        exdates: r.exdates.iter().copied().map(ts).collect(),
        rdates: r.rdates.iter().copied().map(ts).collect(),
    }
}

pub fn recurrence_from(r: Option<&pb::Recurrence>) -> Result<Option<domain::Recurrence>, Status> {
    let Some(r) = r else { return Ok(None) };
    if r.rrule.trim().is_empty() {
        return Err(Status::invalid_argument("recurrence.rrule is required"));
    }
    let mut exdates = Vec::with_capacity(r.exdates.len());
    for t in &r.exdates {
        exdates.push(from_ts("recurrence.exdates", Some(t))?);
    }
    let mut rdates = Vec::with_capacity(r.rdates.len());
    for t in &r.rdates {
        rdates.push(from_ts("recurrence.rdates", Some(t))?);
    }
    Ok(Some(domain::Recurrence {
        rrule: r.rrule.clone(),
        exdates,
        rdates,
    }))
}

pub fn event(e: &domain::Event) -> pb::Event {
    pb::Event {
        id: e.id.to_string(),
        title: e.title.clone(),
        description: e.description.clone(),
        start: Some(ts(e.dtstart)),
        end: Some(ts(e.dtend)),
        timezone: e.timezone.clone(),
        location: Some(location(&e.location)),
        recurrence: e.recurrence.as_ref().map(recurrence),
        status: event_status(e.status) as i32,
        origin: match e.origin {
            domain::EventOrigin::Local => pb::EventOrigin::Local,
            domain::EventOrigin::Ingested => pb::EventOrigin::Ingested,
        } as i32,
        ownership: match e.ownership {
            domain::EventOwnership::Owned => pb::EventOwnership::Owned,
            domain::EventOwnership::Mirror => pb::EventOwnership::Mirror,
        } as i32,
        calendar_source_id: e.calendar_source_id.map(|s| s.to_string()),
        federate: e.federate,
        created_at: Some(ts(e.created_at)),
        updated_at: Some(ts(e.updated_at)),
    }
}

/// The public projection: content only — no provenance, no ownership, no
/// federation metadata (proto PublicEvent).
pub fn public_event(e: &domain::Event, links: Vec<pb::TicketLink>) -> pb::PublicEvent {
    pb::PublicEvent {
        id: e.id.to_string(),
        title: e.title.clone(),
        description: e.description.clone(),
        start: Some(ts(e.dtstart)),
        end: Some(ts(e.dtend)),
        timezone: e.timezone.clone(),
        location: Some(location(&e.location)),
        recurrence: e.recurrence.as_ref().map(recurrence),
        status: event_status(e.status) as i32,
        links,
    }
}

pub fn instance(i: &domain::EventInstance) -> pb::EventInstance {
    pb::EventInstance {
        id: i.id.to_string(),
        event_id: i.event_id.to_string(),
        original_start: Some(ts(i.original_start)),
        start: Some(ts(i.start)),
        end: Some(ts(i.end)),
        status: instance_status(i.status) as i32,
        detached: i.detached,
        title_override: i.title_override.clone(),
        description_override: i.description_override.clone(),
    }
}

/// The public occurrence view with overrides already applied.
pub fn public_instance(
    i: &domain::EventInstance,
    parent: &domain::Event,
    links: Vec<pb::TicketLink>,
) -> pb::PublicInstance {
    pb::PublicInstance {
        id: i.id.to_string(),
        event_id: i.event_id.to_string(),
        start: Some(ts(i.start)),
        end: Some(ts(i.end)),
        status: instance_status(i.status) as i32,
        title: i
            .title_override
            .clone()
            .unwrap_or_else(|| parent.title.clone()),
        description: i
            .description_override
            .clone()
            .unwrap_or_else(|| parent.description.clone()),
        links,
    }
}

pub fn link(l: &domain::TicketLink) -> pb::TicketLink {
    pb::TicketLink {
        id: l.id.to_string(),
        owner: Some(match l.owner {
            domain::LinkOwner::Event(e) => pb::ticket_link::Owner::EventId(e.to_string()),
            domain::LinkOwner::Instance(i) => pb::ticket_link::Owner::InstanceId(i.to_string()),
        }),
        kind: link_kind(l.kind) as i32,
        label: l.label.clone(),
        url: l.url.clone(),
        position: l.position,
    }
}

pub fn source(s: &domain::CalendarSource, event_count: i64) -> pb::CalendarSource {
    pb::CalendarSource {
        id: s.id.to_string(),
        name: s.name.clone(),
        url: s.url.clone(),
        status: sync_status(s.sync_status) as i32,
        last_synced_at: opt_ts(s.last_synced_at),
        last_error: s.last_error.clone(),
        event_count: event_count.min(i32::MAX as i64) as i32,
        created_at: Some(ts(s.created_at)),
    }
}

/// Organizer contact view (authenticated path only).
pub fn attendee_contact(a: &domain::Attendee) -> pb::AttendeeContact {
    pb::AttendeeContact {
        id: a.id.to_string(),
        alias: a.alias.clone(),
        status: rsvp_status(a.status) as i32,
        state: rsvp_state(a.state) as i32,
        email: a.email.clone(),
        phone: a.phone.clone(),
        phone_verified: a.phone_verified,
        email_notifications_opt_in: a.email_notifications_opt_in,
        sms_notifications_opt_in: a.sms_notifications_opt_in,
        created_at: Some(ts(a.created_at)),
        confirmed_at: opt_ts(a.confirmed_at),
    }
}

/// The guest's own RSVP, returned only to a magic-link holder.
pub fn self_rsvp(
    a: &domain::Attendee,
    event_title: &str,
    instance_start: DateTime<Utc>,
) -> pb::SelfRsvp {
    pb::SelfRsvp {
        id: a.id.to_string(),
        instance_id: a.instance_id.to_string(),
        alias: a.alias.clone(),
        status: rsvp_status(a.status) as i32,
        state: rsvp_state(a.state) as i32,
        email: a.email.clone(),
        phone: a.phone.clone(),
        email_notifications_opt_in: a.email_notifications_opt_in,
        sms_notifications_opt_in: a.sms_notifications_opt_in,
        event_title: event_title.to_owned(),
        instance_start: Some(ts(instance_start)),
    }
}

pub fn attachment(a: &domain::Attachment, base_url: &str) -> pb::Attachment {
    pb::Attachment {
        id: a.id.to_string(),
        sha256_hex: a.sha256_hex(),
        file_name: a.file_name.clone(),
        content_type: a.content_type.clone(),
        size_bytes: a.size_bytes,
        url: format!(
            "{}/attachments/{}",
            base_url.trim_end_matches('/'),
            a.storage_key
        ),
        created_at: Some(ts(a.created_at)),
    }
}
