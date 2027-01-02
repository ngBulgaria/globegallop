//! The featured race's part of the HTTP API.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::accounts::normalize_email;
use crate::api_error::{ApiError, reply};
use crate::auth::limit;
use crate::clock::now;
use crate::request::{Client, SignedIn};

/// `GET /featured`: the schedule, the race on now (its room's code, to
/// watch it) and the last results.
pub async fn schedule(
    State(app): State<AppState>,
    signed_in: Option<SignedIn>,
) -> Result<Response, ApiError> {
    let account = signed_in.map(|SignedIn(a)| a.id);
    let mut body = app.auth.featured.schedule(now(), account).await?;
    body["live"] = serde_json::from_str(&app.game.featured.get()).unwrap_or_default();
    Ok(reply(StatusCode::OK, body))
}

#[derive(Deserialize)]
pub struct PageQuery {
    pub page: Option<u32>,
}

/// `GET /featured/past?page=`: the races that are over ([`Featured::past`]).
pub async fn past(
    State(app): State<AppState>,
    client: Client,
    signed_in: Option<SignedIn>,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let account = signed_in.map(|SignedIn(a)| a.id);
    let body = app.auth.featured.past(q.page.unwrap_or(1), account).await?;
    Ok(reply(StatusCode::OK, body))
}

/// `GET /featured/summaries`: how the last races went, rider by rider
/// ([`Featured::summaries`]; nobody is named in them).
pub async fn summaries(State(app): State<AppState>, client: Client) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let body = app.auth.featured.summaries().await?;
    Ok(reply(StatusCode::OK, body))
}

#[derive(Deserialize)]
pub struct RaceQuery {
    pub race: i64,
}

/// `GET /featured/replay?race=`: a race that is over, with its highlights
/// ([`Featured::replay`]).
pub async fn replay(
    State(app): State<AppState>,
    client: Client,
    signed_in: Option<SignedIn>,
    Query(q): Query<RaceQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let account = signed_in.map(|SignedIn(a)| a.id);
    let race = app.auth.featured.replay(q.race, account).await?;
    Ok(reply(StatusCode::OK, race.ok_or(ApiError::NotFound)?))
}

/// `GET /featured/recording?race=`: its recording, packed
/// ([`Featured::recording`]), for the page to ride again.
pub async fn recording(
    State(app): State<AppState>,
    client: Client,
    Query(q): Query<RaceQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let data = app.auth.featured.recording(q.race).await?;
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    Ok((headers, data.ok_or(ApiError::NotFound)?).into_response())
}

#[derive(Deserialize)]
pub struct SeatBody {
    race: i64,
    /// One email when the room opens, to this address (the account's own).
    #[serde(default)]
    remind: Option<String>,
    /// Agrees to be shown on airace.fun (needed once, before the first seat).
    #[serde(default)]
    agree: bool,
}

/// `POST /featured/seat`: a seat in that race (and a reminder, if asked).
pub async fn take_seat(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<SeatBody>,
) -> Result<Response, ApiError> {
    let auth = &app.auth;
    // No consent, no seat.
    if body.agree {
        auth.featured.agree(account.id, now()).await?;
    } else if !auth.featured.agreed(account.id).await? {
        return Err(ApiError::NeedsConsent);
    }
    let remind = match body.remind.as_deref() {
        Some(raw) => {
            let email = normalize_email(raw).ok_or(ApiError::BadEmail)?;
            if !auth.accounts.is_their_email(account.id, &email).await? {
                return Err(ApiError::NotYourEmail);
            }
            Some(email)
        }
        None => None,
    };
    (auth.featured.take_seat(account.id, body.race, now())).await?;
    if let Some(email) = remind {
        let site = app
            .sites
            .origin(app.sites.of(&headers), &headers, client.https);
        (auth.featured.remind(account.id, body.race, &email, &site)).await?;
    }
    Ok(reply(
        StatusCode::OK,
        json!({ "seat": body.race, "remind": body.remind.is_some() }),
    ))
}

/// `POST /featured/give-up`: the seat in that race back.
pub async fn give_up(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<SeatBody>,
) -> Result<Response, ApiError> {
    (app.auth.featured.give_up(account.id, body.race, now())).await?;
    Ok(reply(StatusCode::OK, json!({ "seat": null })))
}

#[derive(Deserialize)]
pub struct ConsentBody {
    agree: bool,
}

/// `POST /featured/consent {agree}`: shown on airace.fun from now on, or no
/// longer (M30 C). Taking it back gives up a seat whose race's seats are
/// still open; the answer says which seat is left.
pub async fn consent(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<ConsentBody>,
) -> Result<Response, ApiError> {
    let featured = &app.auth.featured;
    let now = now();
    if body.agree {
        featured.agree(account.id, now).await?;
    } else {
        featured.withdraw(account.id, now).await?;
    }
    let name = account.name.filter(|_| body.agree);
    app.game.show_in_featured(account.id, name).await;
    let seat = featured.seat_of(account.id, now).await?;
    Ok(reply(
        StatusCode::OK,
        json!({ "agreed": body.agree, "seat": seat }),
    ))
}

/// `DELETE /featured/records`: your records on airace.fun, deleted for good;
/// your consent is taken back with them. Answers like [`consent`].
pub async fn delete_records(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
) -> Result<Response, ApiError> {
    let featured = &app.auth.featured;
    let now = now();
    featured.delete_records(account.id, now).await?;
    app.game.show_in_featured(account.id, None).await;
    let seat = featured.seat_of(account.id, now).await?;
    Ok(reply(
        StatusCode::OK,
        json!({ "agreed": false, "seat": seat }),
    ))
}
