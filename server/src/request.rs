//! What a handler knows about the request beyond its body, as axum
//! extractors: who is asking ([`Client`]: address and HTTPS) and which
//! account is signed in ([`SignedIn`], or `Option<SignedIn>`).

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;

use crate::AppState;
use crate::accounts::Account;
use crate::api_error::ApiError;
use crate::auth::session_token;
use crate::limits::client_ip;

/// The client behind the request: its IP (see [`client_ip`]) and whether it
/// came over HTTPS through our proxy (then cookies are marked `Secure`).
#[derive(Debug, Clone, Copy)]
pub struct Client {
    pub ip: IpAddr,
    pub https: bool,
}

impl FromRequestParts<AppState> for Client {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // Served with `into_make_service_with_connect_info`, so the peer is
        // always there; without it (a misconfigured server) count as local.
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map_or(IpAddr::from([127, 0, 0, 1]), |c| c.0.ip());
        let from_proxy = app.trusted_proxies.contains(&peer.to_canonical());
        let https = from_proxy
            && parts
                .headers
                .get("x-forwarded-proto")
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
        Ok(Client {
            ip: client_ip(peer, &parts.headers, &app.trusted_proxies),
            https,
        })
    }
}

/// The signed-in account (from the session cookie). As `SignedIn` it
/// answers 401 `signed_out` without one; as `Option<SignedIn>` it is `None`.
/// While the database is away both answer 500, so nobody looks signed out.
#[derive(Debug, Clone)]
pub struct SignedIn(pub Account);

impl OptionalFromRequestParts<AppState> for SignedIn {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &AppState,
    ) -> Result<Option<Self>, Self::Rejection> {
        let account = app.auth.account(session_token(&parts.headers)).await?;
        Ok(account.map(SignedIn))
    }
}

impl FromRequestParts<AppState> for SignedIn {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &AppState,
    ) -> Result<Self, Self::Rejection> {
        <SignedIn as OptionalFromRequestParts<AppState>>::from_request_parts(parts, app)
            .await?
            .ok_or(ApiError::SignedOut)
    }
}
