// SPDX-License-Identifier: AGPL-3.0-only

//! LinkService: labeled external links (PRD §6.6). Mutations are
//! authenticated; ListLinks is public (links are public page content and
//! carry no personal data).

use domain::{EventId, InstanceId, LinkId, LinkOwner};
use storage::{EventRepo, InstanceRepo, LinkRepo, LinkUpdate, NewLink};
use tonic::{Request, Response, Status};

use crate::authn::require_session;
use crate::convert;
use crate::error::{parse_id, sqlx_status, storage_status};
use crate::proto::events::v1 as pb;
use crate::proto::events::v1::link_service_server::LinkService;
use crate::state::AppState;

pub struct LinksSvc {
    pub state: AppState,
}

fn create_owner(owner: Option<&pb::create_link_request::Owner>) -> Result<LinkOwner, Status> {
    match owner {
        Some(pb::create_link_request::Owner::EventId(id)) => {
            Ok(LinkOwner::Event(parse_id::<EventId>("event_id", id)?))
        }
        Some(pb::create_link_request::Owner::InstanceId(id)) => Ok(LinkOwner::Instance(
            parse_id::<InstanceId>("instance_id", id)?,
        )),
        None => Err(Status::invalid_argument("owner is required")),
    }
}

fn reorder_owner(owner: Option<&pb::reorder_links_request::Owner>) -> Result<LinkOwner, Status> {
    match owner {
        Some(pb::reorder_links_request::Owner::EventId(id)) => {
            Ok(LinkOwner::Event(parse_id::<EventId>("event_id", id)?))
        }
        Some(pb::reorder_links_request::Owner::InstanceId(id)) => Ok(LinkOwner::Instance(
            parse_id::<InstanceId>("instance_id", id)?,
        )),
        None => Err(Status::invalid_argument("owner is required")),
    }
}

fn list_owner(owner: Option<&pb::list_links_request::Owner>) -> Result<LinkOwner, Status> {
    match owner {
        Some(pb::list_links_request::Owner::EventId(id)) => {
            Ok(LinkOwner::Event(parse_id::<EventId>("event_id", id)?))
        }
        Some(pb::list_links_request::Owner::InstanceId(id)) => {
            Ok(LinkOwner::Instance(parse_id::<InstanceId>(
                "instance_id",
                id,
            )?))
        }
        None => Err(Status::invalid_argument("owner is required")),
    }
}

fn validate_link(label: &str, url: &str) -> Result<(), Status> {
    if label.trim().is_empty() {
        return Err(Status::invalid_argument("label is required"));
    }
    let parsed =
        url::Url::parse(url).map_err(|_| Status::invalid_argument("url is not a valid URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Status::invalid_argument("url must be http(s)"));
    }
    Ok(())
}

#[tonic::async_trait]
impl LinkService for LinksSvc {
    async fn create_link(
        &self,
        request: Request<pb::CreateLinkRequest>,
    ) -> Result<Response<pb::CreateLinkResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let owner = create_owner(req.owner.as_ref())?;
        validate_link(&req.label, &req.url)?;

        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        // Surface a clean not-found instead of an FK violation.
        match owner {
            LinkOwner::Event(id) => {
                EventRepo::get(&mut conn, id)
                    .await
                    .map_err(storage_status)?;
            }
            LinkOwner::Instance(id) => {
                InstanceRepo::get(&mut conn, id)
                    .await
                    .map_err(storage_status)?;
            }
        }
        let link = LinkRepo::create(
            &mut conn,
            &NewLink {
                owner,
                kind: convert::link_kind_from(req.kind),
                label: req.label.trim().to_owned(),
                url: req.url,
            },
        )
        .await
        .map_err(storage_status)?;
        Ok(Response::new(pb::CreateLinkResponse {
            link: Some(convert::link(&link)),
        }))
    }

    async fn update_link(
        &self,
        request: Request<pb::UpdateLinkRequest>,
    ) -> Result<Response<pb::UpdateLinkResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let id: LinkId = parse_id("id", &req.id)?;
        validate_link(&req.label, &req.url)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let link = LinkRepo::update(
            &mut conn,
            id,
            &LinkUpdate {
                kind: convert::link_kind_from(req.kind),
                label: req.label.trim().to_owned(),
                url: req.url,
            },
        )
        .await
        .map_err(storage_status)?;
        Ok(Response::new(pb::UpdateLinkResponse {
            link: Some(convert::link(&link)),
        }))
    }

    async fn delete_link(
        &self,
        request: Request<pb::DeleteLinkRequest>,
    ) -> Result<Response<pb::DeleteLinkResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: LinkId = parse_id("id", &request.into_inner().id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        LinkRepo::delete(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::DeleteLinkResponse {}))
    }

    async fn reorder_links(
        &self,
        request: Request<pb::ReorderLinksRequest>,
    ) -> Result<Response<pb::ReorderLinksResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let owner = reorder_owner(req.owner.as_ref())?;
        let ids = req
            .link_ids
            .iter()
            .map(|id| parse_id::<LinkId>("link_ids", id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        let links = LinkRepo::reorder(&mut tx, owner, &ids)
            .await
            .map_err(|e| match e {
                storage::StorageError::InvalidState(msg) => Status::invalid_argument(msg),
                other => storage_status(other),
            })?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::ReorderLinksResponse {
            links: links.iter().map(convert::link).collect(),
        }))
    }

    async fn list_links(
        &self,
        request: Request<pb::ListLinksRequest>,
    ) -> Result<Response<pb::ListLinksResponse>, Status> {
        // Public: links are page content (no personal data).
        let req = request.into_inner();
        let owner = list_owner(req.owner.as_ref())?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let links = LinkRepo::list_for_owner(&mut conn, owner)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::ListLinksResponse {
            links: links.iter().map(convert::link).collect(),
        }))
    }
}
