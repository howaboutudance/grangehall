// SPDX-License-Identifier: AGPL-3.0-only

//! Labeled external links (PRD §6.6): owned by exactly one of an event or
//! an occurrence (the schema CHECK enforces it), ordered by `position`
//! within their owner.

use chrono::{DateTime, Utc};
use domain::{EventId, InstanceId, LinkId, LinkKind, LinkOwner, TicketLink};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError, parse_col};

#[derive(Debug, Clone)]
pub struct NewLink {
    pub owner: LinkOwner,
    pub kind: LinkKind,
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct LinkUpdate {
    pub kind: LinkKind,
    pub label: String,
    pub url: String,
}

struct LinkRow {
    id: Uuid,
    event_id: Option<Uuid>,
    instance_id: Option<Uuid>,
    kind: String,
    label: String,
    url: String,
    position: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn into_link(r: LinkRow) -> Result<TicketLink> {
    let owner = match (r.event_id, r.instance_id) {
        (Some(e), None) => LinkOwner::Event(EventId(e)),
        (None, Some(i)) => LinkOwner::Instance(InstanceId(i)),
        _ => {
            return Err(StorageError::Corrupt(format!(
                "ticket_links.{} owner violates exactly-one",
                r.id
            )));
        }
    };
    Ok(TicketLink {
        id: LinkId(r.id),
        owner,
        kind: parse_col(LinkKind::parse(&r.kind), "ticket_links", "kind", &r.kind)?,
        label: r.label,
        url: r.url,
        position: r.position,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}

fn owner_cols(owner: LinkOwner) -> (Option<Uuid>, Option<Uuid>) {
    match owner {
        LinkOwner::Event(e) => (Some(e.0), None),
        LinkOwner::Instance(i) => (None, Some(i.0)),
    }
}

pub struct LinkRepo;

impl LinkRepo {
    /// Creates a link at the end of its owner's display order.
    pub async fn create(conn: &mut PgConnection, new: &NewLink) -> Result<TicketLink> {
        let (event_id, instance_id) = owner_cols(new.owner);
        let row = sqlx::query_as!(
            LinkRow,
            r#"
            INSERT INTO ticket_links (event_id, instance_id, kind, label, url, position)
            VALUES ($1, $2, $3, $4, $5,
                    (SELECT COALESCE(MAX(position) + 1, 0) FROM ticket_links
                     WHERE event_id IS NOT DISTINCT FROM $1
                       AND instance_id IS NOT DISTINCT FROM $2))
            RETURNING id, event_id, instance_id, kind, label, url, position,
                      created_at, updated_at
            "#,
            event_id,
            instance_id,
            new.kind.as_str(),
            new.label,
            new.url,
        )
        .fetch_one(conn)
        .await?;
        into_link(row)
    }

    pub async fn get(conn: &mut PgConnection, id: LinkId) -> Result<TicketLink> {
        let row = sqlx::query_as!(
            LinkRow,
            r#"
            SELECT id, event_id, instance_id, kind, label, url, position,
                   created_at, updated_at
            FROM ticket_links WHERE id = $1
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_link(row)
    }

    pub async fn update(
        conn: &mut PgConnection,
        id: LinkId,
        up: &LinkUpdate,
    ) -> Result<TicketLink> {
        let row = sqlx::query_as!(
            LinkRow,
            r#"
            UPDATE ticket_links
            SET kind = $2, label = $3, url = $4, updated_at = now()
            WHERE id = $1
            RETURNING id, event_id, instance_id, kind, label, url, position,
                      created_at, updated_at
            "#,
            id.0,
            up.kind.as_str(),
            up.label,
            up.url,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_link(row)
    }

    pub async fn delete(conn: &mut PgConnection, id: LinkId) -> Result<()> {
        let res = sqlx::query!("DELETE FROM ticket_links WHERE id = $1", id.0)
            .execute(conn)
            .await?;
        if res.rows_affected() == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    /// One owner's links in display order.
    pub async fn list_for_owner(
        conn: &mut PgConnection,
        owner: LinkOwner,
    ) -> Result<Vec<TicketLink>> {
        let (event_id, instance_id) = owner_cols(owner);
        let rows = sqlx::query_as!(
            LinkRow,
            r#"
            SELECT id, event_id, instance_id, kind, label, url, position,
                   created_at, updated_at
            FROM ticket_links
            WHERE event_id IS NOT DISTINCT FROM $1
              AND instance_id IS NOT DISTINCT FROM $2
            ORDER BY position, created_at, id
            "#,
            event_id,
            instance_id,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_link).collect()
    }

    /// Reorders one owner's links. `ids` must be exactly that owner's link
    /// set (proto ReorderLinksRequest); anything else is `InvalidState`
    /// and nothing changes.
    pub async fn reorder(
        conn: &mut PgConnection,
        owner: LinkOwner,
        ids: &[LinkId],
    ) -> Result<Vec<TicketLink>> {
        let existing = Self::list_for_owner(&mut *conn, owner).await?;
        let mut expected: Vec<Uuid> = existing.iter().map(|l| l.id.0).collect();
        expected.sort_unstable();
        let mut given: Vec<Uuid> = ids.iter().map(|l| l.0).collect();
        given.sort_unstable();
        if expected != given {
            return Err(StorageError::InvalidState(
                "reorder ids must be exactly the owner's links".into(),
            ));
        }

        let raw: Vec<Uuid> = ids.iter().map(|l| l.0).collect();
        sqlx::query!(
            r#"
            UPDATE ticket_links AS t
            SET position = ord.pos::int, updated_at = now()
            FROM UNNEST($1::uuid[]) WITH ORDINALITY AS ord(id, pos)
            WHERE t.id = ord.id
            "#,
            &raw,
        )
        .execute(&mut *conn)
        .await?;
        Self::list_for_owner(conn, owner).await
    }
}
