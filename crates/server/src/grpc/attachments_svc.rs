// SPDX-License-Identifier: AGPL-3.0-only

//! AttachmentService: direct-upload targets and content-hash finalization
//! (DESIGN §6.2). All RPCs authenticated. The bytes travel over a plain
//! PUT to the returned upload URL (crate::public); the rows dedup by
//! sha256.

use attachments::storage_key;
use domain::{AttachmentId, EventId};
use storage::{AttachmentRepo, EventRepo, NewAttachment};
use tonic::{Request, Response, Status};

use crate::authn::require_session;
use crate::convert;
use crate::error::{parse_id, sqlx_status, storage_status};
use crate::proto::events::v1 as pb;
use crate::proto::events::v1::attachment_service_server::AttachmentService;
use crate::state::AppState;

/// Upload ceiling; also enforced on the PUT route body.
pub const MAX_ATTACHMENT_BYTES: i64 = 25 * 1024 * 1024;

pub struct AttachmentsSvc {
    pub state: AppState,
}

fn parse_sha256(hex_str: &str) -> Result<Vec<u8>, Status> {
    let bytes = hex::decode(hex_str)
        .map_err(|_| Status::invalid_argument("sha256_hex is not valid hex"))?;
    if bytes.len() != 32 {
        return Err(Status::invalid_argument("sha256_hex must be 32 bytes"));
    }
    Ok(bytes)
}

#[tonic::async_trait]
impl AttachmentService for AttachmentsSvc {
    async fn start_upload(
        &self,
        request: Request<pb::StartUploadRequest>,
    ) -> Result<Response<pb::StartUploadResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        if req.file_name.trim().is_empty() {
            return Err(Status::invalid_argument("file_name is required"));
        }
        if req.size_bytes <= 0 || req.size_bytes > MAX_ATTACHMENT_BYTES {
            return Err(Status::invalid_argument(format!(
                "size_bytes must be between 1 and {MAX_ATTACHMENT_BYTES}"
            )));
        }
        let sha256 = parse_sha256(&req.sha256_hex)?;

        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        // Dedup by content hash (DESIGN §5 ATTACHMENT).
        if let Some(existing) = AttachmentRepo::get_by_hash(&mut conn, &sha256)
            .await
            .map_err(storage_status)?
        {
            let upload_url = if existing.finalized {
                String::new()
            } else {
                upload_url(&self.state.cfg.base_url, existing.id)
            };
            return Ok(Response::new(pb::StartUploadResponse {
                attachment_id: existing.id.to_string(),
                upload_url,
                already_exists: existing.finalized,
            }));
        }

        let attachment = AttachmentRepo::create_pending(
            &mut conn,
            &NewAttachment {
                storage_key: storage_key(&sha256),
                sha256,
                file_name: req.file_name.trim().to_owned(),
                content_type: if req.content_type.is_empty() {
                    "application/octet-stream".into()
                } else {
                    req.content_type
                },
                size_bytes: req.size_bytes,
            },
        )
        .await
        .map_err(storage_status)?;
        Ok(Response::new(pb::StartUploadResponse {
            attachment_id: attachment.id.to_string(),
            upload_url: upload_url(&self.state.cfg.base_url, attachment.id),
            already_exists: false,
        }))
    }

    async fn finalize_upload(
        &self,
        request: Request<pb::FinalizeUploadRequest>,
    ) -> Result<Response<pb::FinalizeUploadResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let id: AttachmentId = parse_id("attachment_id", &request.into_inner().attachment_id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let attachment = AttachmentRepo::get(&mut conn, id)
            .await
            .map_err(storage_status)?;
        // The bytes must actually be there (the PUT verified their hash).
        let present = self
            .state
            .store
            .exists(&attachment.storage_key)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "object store failure");
                Status::internal("internal error")
            })?;
        if !present {
            return Err(Status::failed_precondition(
                "upload the file body before finalizing",
            ));
        }
        let attachment = AttachmentRepo::finalize(&mut conn, id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::FinalizeUploadResponse {
            attachment: Some(convert::attachment(&attachment, &self.state.cfg.base_url)),
        }))
    }

    async fn list_attachments(
        &self,
        request: Request<pb::ListAttachmentsRequest>,
    ) -> Result<Response<pb::ListAttachmentsResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let event_id: EventId = parse_id("event_id", &request.into_inner().event_id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        let attachments = AttachmentRepo::list_for_event(&mut conn, event_id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::ListAttachmentsResponse {
            attachments: attachments
                .iter()
                .map(|a| convert::attachment(a, &self.state.cfg.base_url))
                .collect(),
        }))
    }

    async fn attach_to_event(
        &self,
        request: Request<pb::AttachToEventRequest>,
    ) -> Result<Response<pb::AttachToEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let event_id: EventId = parse_id("event_id", &req.event_id)?;
        let attachment_id: AttachmentId = parse_id("attachment_id", &req.attachment_id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        EventRepo::get(&mut conn, event_id)
            .await
            .map_err(storage_status)?;
        AttachmentRepo::get(&mut conn, attachment_id)
            .await
            .map_err(storage_status)?;
        AttachmentRepo::attach_to_event(&mut conn, event_id, attachment_id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::AttachToEventResponse {}))
    }

    async fn detach_from_event(
        &self,
        request: Request<pb::DetachFromEventRequest>,
    ) -> Result<Response<pb::DetachFromEventResponse>, Status> {
        require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        let event_id: EventId = parse_id("event_id", &req.event_id)?;
        let attachment_id: AttachmentId = parse_id("attachment_id", &req.attachment_id)?;
        let mut conn = self.state.db.acquire().await.map_err(sqlx_status)?;
        AttachmentRepo::detach_from_event(&mut conn, event_id, attachment_id)
            .await
            .map_err(storage_status)?;
        Ok(Response::new(pb::DetachFromEventResponse {}))
    }
}

fn upload_url(base_url: &str, id: AttachmentId) -> String {
    format!("{}/api/uploads/{id}", base_url.trim_end_matches('/'))
}
