// SPDX-License-Identifier: AGPL-3.0-only

//! AuthService: login/logout/session over the single admin credential
//! (DESIGN §6.3). Login is rate-limited; the session rides an httpOnly
//! Secure cookie issued through response metadata (ADR-001).

use tonic::{Request, Response, Status};

use crate::authn::{self, clear_session_cookie, session_cookie, session_token};
use crate::error::storage_status;
use crate::proto::events::v1 as pb;
use crate::proto::events::v1::auth_service_server::AuthService;
use crate::ratelimit::client_key;
use crate::state::AppState;

pub struct AuthSvc {
    pub state: AppState,
}

fn set_cookie<T>(resp: &mut Response<T>, value: String) {
    if let Ok(v) = value.parse() {
        resp.metadata_mut().insert("set-cookie", v);
    }
}

#[tonic::async_trait]
impl AuthService for AuthSvc {
    async fn login(
        &self,
        request: Request<pb::LoginRequest>,
    ) -> Result<Response<pb::LoginResponse>, Status> {
        let key = client_key(request.metadata());
        if !self.state.login_limiter.allow(&key) {
            return Err(Status::resource_exhausted(
                "too many login attempts; try again later",
            ));
        }
        let req = request.into_inner();
        let mut conn = self
            .state
            .db
            .acquire()
            .await
            .map_err(crate::error::sqlx_status)?;
        let ok = storage::AdminCredentialRepo::verify(&mut conn, &req.username, &req.password)
            .await
            .map_err(storage_status)?;
        if !ok {
            return Err(Status::unauthenticated("invalid credentials"));
        }
        let token = storage::SessionRepo::create(&mut conn, authn::session_ttl())
            .await
            .map_err(storage_status)?;
        let mut resp = Response::new(pb::LoginResponse {});
        set_cookie(&mut resp, session_cookie(&token));
        Ok(resp)
    }

    async fn logout(
        &self,
        request: Request<pb::LogoutRequest>,
    ) -> Result<Response<pb::LogoutResponse>, Status> {
        if let Some(token) = session_token(request.metadata()) {
            let mut conn = self
                .state
                .db
                .acquire()
                .await
                .map_err(crate::error::sqlx_status)?;
            storage::SessionRepo::revoke(&mut conn, &token)
                .await
                .map_err(storage_status)?;
        }
        let mut resp = Response::new(pb::LogoutResponse {});
        set_cookie(&mut resp, clear_session_cookie());
        Ok(resp)
    }

    async fn get_session(
        &self,
        request: Request<pb::GetSessionRequest>,
    ) -> Result<Response<pb::GetSessionResponse>, Status> {
        let mut conn = self
            .state
            .db
            .acquire()
            .await
            .map_err(crate::error::sqlx_status)?;
        let session = match session_token(request.metadata()) {
            Some(token) => storage::SessionRepo::validate(&mut conn, &token)
                .await
                .map_err(storage_status)?,
            None => None,
        };
        let resp = match session {
            Some(_) => pb::GetSessionResponse {
                authenticated: true,
                username: storage::AdminCredentialRepo::username(&mut conn)
                    .await
                    .map_err(storage_status)?,
            },
            None => pb::GetSessionResponse {
                authenticated: false,
                username: String::new(),
            },
        };
        Ok(Response::new(resp))
    }

    async fn change_password(
        &self,
        request: Request<pb::ChangePasswordRequest>,
    ) -> Result<Response<pb::ChangePasswordResponse>, Status> {
        authn::require_session(&self.state.db, request.metadata()).await?;
        let req = request.into_inner();
        if req.new_password.len() < 12 {
            return Err(Status::invalid_argument(
                "new password must be at least 12 characters",
            ));
        }
        let mut conn = self
            .state
            .db
            .acquire()
            .await
            .map_err(crate::error::sqlx_status)?;
        storage::AdminCredentialRepo::change_password(
            &mut conn,
            &req.current_password,
            &req.new_password,
        )
        .await
        .map_err(|e| match e {
            storage::StorageError::InvalidState(_) => {
                Status::unauthenticated("current password does not match")
            }
            other => storage_status(other),
        })?;
        Ok(Response::new(pb::ChangePasswordResponse {}))
    }

    async fn revoke_all_sessions(
        &self,
        request: Request<pb::RevokeAllSessionsRequest>,
    ) -> Result<Response<pb::RevokeAllSessionsResponse>, Status> {
        authn::require_session(&self.state.db, request.metadata()).await?;
        let mut conn = self
            .state
            .db
            .acquire()
            .await
            .map_err(crate::error::sqlx_status)?;
        storage::SessionRepo::revoke_all(&mut conn)
            .await
            .map_err(storage_status)?;
        let mut resp = Response::new(pb::RevokeAllSessionsResponse {});
        set_cookie(&mut resp, clear_session_cookie());
        Ok(resp)
    }
}
