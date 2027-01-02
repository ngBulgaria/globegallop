//! Errors of the HTTP API, in one place: each kind has its status code and
//! the `{"error": code, ...}` body the client reads (`client/js/account.js`).

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiError {
    /// Sign-in is off (no SMTP configured).
    Disabled,
    BadEmail,
    /// Asked too often: try again in this many seconds.
    TooSoon {
        retry_after: u64,
    },
    /// The code was wrong; this many tries are left.
    WrongCode {
        attempts_left: u32,
    },
    /// No code, or it expired or was used up.
    Expired,
    /// The mail server didn't take the email.
    MailFailed,
    /// Needs a signed-in account.
    SignedOut,
    BadName,
    /// Another account holds the name.
    Taken,
    BadSettings,
    TooBig,
    /// The request took too long to arrive or to answer.
    TooSlow,
    /// The featured race's seats are closed (or there is no such race).
    SeatsClosed,
    SeatsFull,
    /// They have a seat in another featured race still to come.
    HaveSeat,
    /// They have no seat in that race.
    NoSeat,
    /// A seat reminder for an address that isn't the account's own.
    NotYourEmail,
    /// A seat needs the consent to be shown on airace.fun first.
    NeedsConsent,
    /// A sign-in handed over from the other site that was used, too late, or
    /// made for another site.
    HandoffExpired,
    /// The featured race has started (or there is no such race): no more bets.
    BetsClosed,
    /// Not a bet: an unknown kind, the wrong runners, a stake below 1.
    BadBet,
    /// A rider in the race bets only on themselves, to win or the top 3.
    OwnHorseOnly,
    /// The stake is more than the wallet holds.
    NoCoins,
    /// The coefficient is shorter than the one shown: this one now
    /// (hundredths).
    OddsChanged {
        coef_x100: u32,
    },
    /// No such horse, or nobody shown on airace.fun by that name (M30 E2).
    NotFound,
    /// Another site's page sent it.
    WrongSite,
    /// Something broke on our side (the database).
    Server,
}

impl ApiError {
    pub fn status(self) -> StatusCode {
        match self {
            ApiError::Disabled | ApiError::MailFailed => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::BadEmail
            | ApiError::WrongCode { .. }
            | ApiError::Expired
            | ApiError::BadName
            | ApiError::BadSettings
            | ApiError::NoSeat
            | ApiError::NotYourEmail
            | ApiError::NeedsConsent
            | ApiError::HandoffExpired
            | ApiError::BadBet
            | ApiError::OwnHorseOnly => StatusCode::BAD_REQUEST,
            ApiError::SeatsClosed
            | ApiError::SeatsFull
            | ApiError::HaveSeat
            | ApiError::BetsClosed
            | ApiError::NoCoins
            | ApiError::OddsChanged { .. } => StatusCode::CONFLICT,
            ApiError::TooSoon { .. } => StatusCode::TOO_MANY_REQUESTS,
            ApiError::SignedOut => StatusCode::UNAUTHORIZED,
            ApiError::Taken => StatusCode::CONFLICT,
            ApiError::TooBig => StatusCode::PAYLOAD_TOO_LARGE,
            ApiError::TooSlow => StatusCode::REQUEST_TIMEOUT,
            ApiError::NotFound => StatusCode::NOT_FOUND,
            ApiError::WrongSite => StatusCode::FORBIDDEN,
            ApiError::Server => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn body(self) -> Value {
        match self {
            ApiError::TooSoon { retry_after } => {
                json!({ "error": "too_soon", "retry_after": retry_after.max(1) })
            }
            ApiError::WrongCode { attempts_left } => {
                json!({ "error": "wrong_code", "attempts_left": attempts_left })
            }
            ApiError::OddsChanged { coef_x100 } => {
                json!({ "error": "odds_changed", "coefficient": coef_x100 as f64 / 100.0 })
            }
            other => json!({ "error": other.code() }),
        }
    }

    fn code(self) -> &'static str {
        match self {
            ApiError::Disabled => "disabled",
            ApiError::BadEmail => "bad_email",
            ApiError::TooSoon { .. } => "too_soon",
            ApiError::WrongCode { .. } => "wrong_code",
            ApiError::Expired => "expired",
            ApiError::MailFailed => "mail_failed",
            ApiError::SignedOut => "signed_out",
            ApiError::BadName => "bad_name",
            ApiError::Taken => "taken",
            ApiError::BadSettings => "bad_settings",
            ApiError::TooBig => "too_big",
            ApiError::TooSlow => "too_slow",
            ApiError::SeatsClosed => "seats_closed",
            ApiError::SeatsFull => "seats_full",
            ApiError::HaveSeat => "have_seat",
            ApiError::NoSeat => "no_seat",
            ApiError::NotYourEmail => "not_your_email",
            ApiError::NeedsConsent => "needs_consent",
            ApiError::HandoffExpired => "handoff_expired",
            ApiError::BetsClosed => "bets_closed",
            ApiError::BadBet => "bad_bet",
            ApiError::OwnHorseOnly => "own_horse_only",
            ApiError::NoCoins => "no_coins",
            ApiError::OddsChanged { .. } => "odds_changed",
            ApiError::NotFound => "not_found",
            ApiError::WrongSite => "wrong_site",
            ApiError::Server => "server",
        }
    }
}

/// A JSON reply that is never cached (every API answer).
pub fn reply(status: StatusCode, body: Value) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        Json(body),
    )
        .into_response()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        reply(self.status(), self.body())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_keep_the_shape_the_client_reads() {
        assert_eq!(ApiError::Taken.body(), json!({ "error": "taken" }));
        assert_eq!(ApiError::Taken.status(), StatusCode::CONFLICT);
        assert_eq!(
            ApiError::TooSoon { retry_after: 0 }.body(),
            json!({ "error": "too_soon", "retry_after": 1 })
        );
        assert_eq!(
            ApiError::WrongCode { attempts_left: 3 }.body(),
            json!({ "error": "wrong_code", "attempts_left": 3 })
        );
        assert_eq!(ApiError::SignedOut.status(), StatusCode::UNAUTHORIZED);
    }
}
