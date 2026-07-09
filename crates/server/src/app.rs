// SPDX-License-Identifier: AGPL-3.0-only

//! Router assembly: one axum host serving the gRPC-Web private API, the
//! public calendar routes, and the static frontend (single origin,
//! DESIGN §9).

use axum::Router;
use tonic::service::Routes;
use tonic_web::GrpcWebLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::grpc::attachments_svc::AttachmentsSvc;
use crate::grpc::auth_svc::AuthSvc;
use crate::grpc::events_svc::EventsSvc;
use crate::grpc::links_svc::LinksSvc;
use crate::grpc::rsvp_svc::RsvpSvc;
use crate::grpc::sources_svc::SourcesSvc;
use crate::proto::events::v1::attachment_service_server::AttachmentServiceServer;
use crate::proto::events::v1::auth_service_server::AuthServiceServer;
use crate::proto::events::v1::calendar_source_service_server::CalendarSourceServiceServer;
use crate::proto::events::v1::event_service_server::EventServiceServer;
use crate::proto::events::v1::link_service_server::LinkServiceServer;
use crate::proto::events::v1::rsvp_service_server::RsvpServiceServer;
use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    // gRPC-Web translation happens in-process (ADR-001, no sidecar). The
    // frontend is same-origin, so no CORS layer is needed.
    let mut builder = Routes::builder();
    builder
        .add_service(AuthServiceServer::new(AuthSvc {
            state: state.clone(),
        }))
        .add_service(EventServiceServer::new(EventsSvc {
            state: state.clone(),
        }))
        .add_service(RsvpServiceServer::new(RsvpSvc {
            state: state.clone(),
        }))
        .add_service(LinkServiceServer::new(LinksSvc {
            state: state.clone(),
        }))
        .add_service(CalendarSourceServiceServer::new(SourcesSvc {
            state: state.clone(),
        }))
        .add_service(AttachmentServiceServer::new(AttachmentsSvc {
            state: state.clone(),
        }));
    let grpc = builder
        .routes()
        .into_axum_router()
        .layer(GrpcWebLayer::new());

    let mut router = crate::public::router(state.clone()).merge(grpc);

    // The built SPA, same origin as both APIs (DESIGN §9). Unknown paths
    // fall back to index.html so client-side routes deep-link.
    if let Some(dist) = &state.cfg.frontend_dist {
        let index = ServeFile::new(format!("{dist}/index.html"));
        router = router.fallback_service(ServeDir::new(dist).fallback(index));
    }
    router
}
