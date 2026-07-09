// SPDX-License-Identifier: AGPL-3.0-only

//! CalendarSourceService: connect/remove sources, trigger syncs, report
//! status (PRD §6.3). All RPCs authenticated. Sync application shares
//! `crate::sync` with the polling worker.

use domain::SourceId;
use storage::CalendarSourceRepo;
use tonic::{Request, Response, Status};

use crate::authn::require_session;
use crate::convert;
use crate::error::{parse_id, sqlx_status, storage_status};
use crate::proto::events::v1 as pb;
use crate::proto::events::v1::calendar_source_service_server::CalendarSourceService;
use crate::state::AppState;
use crate::sync::{SyncError, sync_source};

pub struct SourcesSvc {
    pub state: AppState,
}

impl SourcesSvc {
    async fn source_proto(&self, id: SourceId) -> Result<pb::CalendarSource, Status> {
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let source = CalendarSourceRepo::get(&mut conn, id)
            .await
            .map_err(storage_status)?;
        let count = CalendarSourceRepo::event_count(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(convert::source(&source, count))
    }
}

#[tonic::async_trait]
impl CalendarSourceService for SourcesSvc {
    async fn connect_source(
        &self,
        request: Request<pb::ConnectSourceRequest>,
    ) -> Result<Response<pb::ConnectSourceResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        if req.name.trim().is_empty() {
            return Err(Status::invalid_argument("name is required"));
        }
        let parsed = url::Url::parse(&req.url)
            .map_err(|_| Status::invalid_argument("url is not a valid URL"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(Status::invalid_argument("url must be http(s)"));
        }

        let source = {
            let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
            CalendarSourceRepo::create(&mut conn, req.name.trim(), &req.url)
                .await
                .map_err(storage_status)?
        };

        // First sync happens immediately; a failure is recorded on the
        // source row (visible as sync status), not fatal to connecting.
        if let Err(e) = sync_source(
            &self.state.db,
            self.state.fetcher.as_ref(),
            source.id,
            self.state.cfg.feed_window,
        )
        .await
        {
            tracing::warn!(source = %source.id, error = %e, "initial sync failed");
        }

        Ok(Response::new(pb::ConnectSourceResponse {
            source: Some(self.source_proto(source.id).await?),
        }))
    }

    async fn list_sources(
        &self,
        request: Request<pb::ListSourcesRequest>,
    ) -> Result<Response<pb::ListSourcesResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let sources = CalendarSourceRepo::list(&mut conn)
            .await
            .map_err(storage_status)?;
        let mut out = Vec::with_capacity(sources.len());
        for s in &sources {
            let count = CalendarSourceRepo::event_count(&mut conn, s.id)
                .await
                .map_err(storage_status)?;
            out.push(convert::source(s, count));
        }
        Ok(Response::new(pb::ListSourcesResponse { sources: out }))
    }

    async fn remove_source(
        &self,
        request: Request<pb::RemoveSourceRequest>,
    ) -> Result<Response<pb::RemoveSourceResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: SourceId = parse_id("id", &request.into_inner().id)?;
        // Mirrors are removed with the source; adopted events survive
        // (their source link nulls out — proto RemoveSourceRequest).
        let mut tx = self.state.db.begin().await.map_err(sqlx_status)?;
        CalendarSourceRepo::delete_mirrors(&mut tx, id)
            .await
            .map_err(storage_status)?;
        CalendarSourceRepo::delete(&mut tx, id)
            .await
            .map_err(storage_status)?;
        tx.commit().await.map_err(sqlx_status)?;
        Ok(Response::new(pb::RemoveSourceResponse {}))
    }

    async fn sync_source(
        &self,
        request: Request<pb::SyncSourceRequest>,
    ) -> Result<Response<pb::SyncSourceResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: SourceId = parse_id("id", &request.into_inner().id)?;
        match sync_source(
            &self.state.db,
            self.state.fetcher.as_ref(),
            id,
            self.state.cfg.feed_window,
        )
        .await
        {
            // Success and fetch failures both report through the source
            // row's sync status; only storage-level trouble is an error.
            Ok(_) | Err(SyncError::Fetch(_)) => {}
            Err(SyncError::Storage(e)) => return Err(storage_status(e)),
            Err(e) => {
                tracing::error!(source = %id, error = %e, "sync failed");
            }
        }
        Ok(Response::new(pb::SyncSourceResponse {
            source: Some(self.source_proto(id).await?),
        }))
    }
}
