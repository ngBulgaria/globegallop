//! Email sign-in over HTTP, and the names riders get in the game.
//!
//! - `POST /auth/start {email}` emails a 6-digit code.
//! - `POST /auth/verify {email, code}` signs in: an HttpOnly cookie carries
//!   the session (the WebSocket handshake sends it along, so `Hello` needs
//!   nothing new).
//! - `GET /auth/me`, `POST /auth/logout`, `POST /auth/logout-everywhere`
//!   (all devices), `POST /account/name {name}` (lock
//!   a display name), `PUT /account/settings {settings}` (the client's
//!   settings, a JSON object kept as is), `DELETE /account`,
//!   `GET /names/check?name=`.
//! - `GET /leaderboard?by=km|unseats|falls&period=week|month|all&page=`: ten
//!   riders, and your own row.
//! - `GET /totals`: how many riders signed up and how far they rode together.
//! - One account on both sites (M30 C): the same email signs in to the same
//!   account on either. `POST /auth/handoff/start` (signed in) gives a link to
//!   the other site carrying a one-time token good for a minute; there
//!   `POST /auth/handoff {token}` trades it for a session of that site's own.
//!   The page `client/handoff/` asks first, on the site you are signed in on.
//!
//! Signed-in players always ride under their locked name; guests can't use
//! a name someone has locked. Emails, codes and tokens are never logged.

use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use gallop_shared::names::clean_name;
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

use crate::AppState;
use crate::accounts::{
    self, Account, Accounts, BoardBy, CODE_RESEND_S, CODE_TTL_S, CODES_PER_HOUR, CodeError,
    NameError, Period, SESSION_TTL_S, Totals, inbox_of, normalize_email,
};
use crate::api_error::{ApiError, reply};
use crate::featured::Featured;
use crate::game::{Save, SavedAccount};
use crate::limits::WindowLimiter;
use crate::locks::lock;
use crate::mail::{MailError, Mailer};
use crate::request::{Client, SignedIn};
use crate::saves::{SaveQueue, with_waiting};
use crate::sites::Site;
use crate::stable::Stable;

/// The session cookie.
pub const COOKIE: &str = "gallop_account";
/// Largest settings object kept for an account, as JSON text.
pub const MAX_SETTINGS_BYTES: usize = 2048;
/// Per address: sign-in emails per hour, code checks per hour.
const EMAILS_PER_IP_HOUR: usize = 10;
const VERIFIES_PER_IP_HOUR: usize = 30;
/// Per address: sign-ins handed to the other site per hour.
const HANDOFFS_PER_IP_HOUR: usize = 30;
/// Sign-in emails per hour to everybody together, however many addresses ask:
/// what a flood can cost at most in mail and in the domain's good name.
const EMAILS_PER_HOUR: usize = 200;
const HOUR: Duration = Duration::from_secs(3600);
/// Per address: name checks per minute (the lobby asks as you type, after a pause).
const NAME_CHECKS_PER_IP_MINUTE: usize = 60;
/// Per address: leaderboard pages per minute.
const BOARDS_PER_IP_MINUTE: usize = 60;
const MINUTE: Duration = Duration::from_secs(60);
/// `/totals` asks the database at most this often, however many ask us.
const TOTALS_TTL: Duration = MINUTE;
/// Progress that couldn't be saved is tried again this often.
const SAVE_AGAIN: Duration = Duration::from_secs(10);

/// What [`Auth::rider`] found out about a connecting rider.
#[derive(Debug, Clone, PartialEq)]
pub struct RiderAccount {
    pub name: Option<String>,
    /// Signed in: the account id, saved progress and place.
    pub account: Option<SavedAccount>,
    /// They agreed to be shown on airace.fun.
    pub shown: bool,
}

pub struct Auth {
    pub(crate) accounts: Accounts,
    /// The featured race's schedule, in the same database.
    pub featured: Arc<Featured>,
    saves: SaveQueue,
    mailer: Mailer,
    emails_per_ip: WindowLimiter,
    /// By inbox ([`inbox_of`]), hashed with `inbox_key` so no address is kept.
    emails_per_inbox_minute: WindowLimiter<u64>,
    emails_per_inbox_hour: WindowLimiter<u64>,
    inbox_key: RandomState,
    emails: WindowLimiter<()>,
    verifies_per_ip: WindowLimiter,
    handoffs_per_ip: WindowLimiter,
    name_checks_per_ip: WindowLimiter,
    pub(crate) boards_per_ip: WindowLimiter,
    /// The last totals, and when they were read.
    totals: Mutex<Option<(Instant, Totals)>>,
}

impl Auth {
    /// The mail sender (seat reminders, M30 A2).
    pub fn mailer(&self) -> Mailer {
        self.mailer.clone()
    }

    pub fn new(accounts: Accounts, mailer: Mailer, stable: Stable) -> Self {
        Self {
            featured: Arc::new(Featured::new(accounts.db(), stable)),
            accounts,
            saves: SaveQueue::default(),
            mailer,
            emails_per_ip: WindowLimiter::new(EMAILS_PER_IP_HOUR, HOUR),
            emails_per_inbox_minute: WindowLimiter::new(
                1,
                Duration::from_secs(CODE_RESEND_S as u64),
            ),
            emails_per_inbox_hour: WindowLimiter::new(CODES_PER_HOUR as usize, HOUR),
            inbox_key: RandomState::new(),
            emails: WindowLimiter::new(EMAILS_PER_HOUR, HOUR),
            verifies_per_ip: WindowLimiter::new(VERIFIES_PER_IP_HOUR, HOUR),
            handoffs_per_ip: WindowLimiter::new(HANDOFFS_PER_IP_HOUR, HOUR),
            name_checks_per_ip: WindowLimiter::new(NAME_CHECKS_PER_IP_MINUTE, MINUTE),
            boards_per_ip: WindowLimiter::new(BOARDS_PER_IP_MINUTE, MINUTE),
            totals: Mutex::new(None),
        }
    }

    /// Counts a sign-in email to `email` (normalized): one a minute and 5 an
    /// hour per inbox, and [`EMAILS_PER_HOUR`] in all. The database limits each
    /// address the same way, also across restarts, but takes "ada+1@" and
    /// "ada+2@" for two.
    fn may_email(&self, email: &str, now: Instant) -> Result<(), ApiError> {
        let inbox = self.inbox_key.hash_one(inbox_of(email));
        self.emails_per_inbox_minute
            .check_key(inbox, now)
            .and_then(|()| self.emails_per_inbox_hour.check_key(inbox, now))
            .map_err(too_soon)?;
        self.emails.check_key((), now).map_err(|wait| {
            warn!("no more sign-in emails for now: {EMAILS_PER_HOUR} in the last hour");
            too_soon(wait)
        })
    }

    /// The account a session token belongs to, if it is still valid, with
    /// what it rode until now (also what isn't saved yet).
    pub(crate) async fn account(&self, token: Option<String>) -> accounts::Result<Option<Account>> {
        let Some(token) = token else {
            return Ok(None);
        };
        // Looked at first: what is stored after this is in the account read.
        let waiting = self.saves.waiting();
        let account = self.accounts.account_for_token(&token, now()).await?;
        Ok(account.map(|a| with_waiting(a, &waiting)))
    }

    /// Who a connecting rider is: the name they get (a signed-in player's
    /// locked name; otherwise the name from `Hello` if it follows the rules
    /// and nobody else has locked it; otherwise none, a made-up name) and,
    /// signed in, their account id and saved progress. An error (the
    /// database is away) only for somebody with a session: riding as a guest
    /// they would lose what they ride. Guests ride on under a made-up name.
    pub async fn rider(
        &self,
        token: Option<String>,
        hello: Option<String>,
    ) -> accounts::Result<RiderAccount> {
        let account = self.account(token).await?;
        let shown = account.as_ref().is_some_and(|a| a.shown_on_airace);
        let saved = account.as_ref().map(|a| SavedAccount {
            id: a.id,
            progress_m: a.progress_m,
            tally: a.tally,
            place: a.place,
        });
        if let Some(name) = account.as_ref().and_then(|a| a.name.clone()) {
            return Ok(RiderAccount {
                name: Some(name),
                account: saved,
                shown,
            });
        }
        let Some(name) = hello.as_deref().and_then(clean_name) else {
            return Ok(RiderAccount {
                name: None,
                account: saved,
                shown,
            });
        };
        let free = match self.accounts.name_owner(&name).await {
            Ok(owner) => owner.is_none() || owner == account.map(|a| a.id),
            Err(e) => {
                warn!("is a name locked: {e}");
                false
            }
        };
        Ok(RiderAccount {
            name: free.then_some(name),
            account: saved,
            shown,
        })
    }

    /// Takes signed-in players' progress, tally and place to be saved by the
    /// next [`Self::store_saves`].
    pub fn queue_saves(&self, saves: Vec<Save>) {
        for save in saves {
            self.saves.push(save);
        }
    }

    /// Saves what is queued; what fails stays queued.
    pub async fn store_saves(&self) {
        self.saves.store(&self.accounts, now()).await;
    }

    /// Tries failed saves again every [`SAVE_AGAIN`], for as long as the
    /// server runs.
    pub fn spawn_save_retries(self: &Arc<Self>) {
        let auth = self.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(SAVE_AGAIN);
            loop {
                timer.tick().await;
                if !auth.saves.is_empty() {
                    auth.store_saves().await;
                }
            }
        });
    }

    /// All accounts together, at most [`TOTALS_TTL`] old.
    async fn totals(&self) -> accounts::Result<Totals> {
        if let Some((at, totals)) = *lock(&self.totals)
            && at.elapsed() < TOTALS_TTL
        {
            return Ok(totals);
        }
        let totals = self.accounts.totals().await?;
        *lock(&self.totals) = Some((Instant::now(), totals));
        Ok(totals)
    }

    /// Deletes expired sign-in codes and sessions (see [`Accounts::sweep`]).
    pub async fn sweep(&self) {
        if let Err(e) = self.accounts.sweep(now()).await {
            warn!("sweeping the database: {e}");
        }
    }

    /// Sweeps now and then every `every`, for as long as the server runs.
    pub fn spawn_sweeper(self: &Arc<Self>, every: Duration) {
        let auth = self.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(every);
            loop {
                timer.tick().await;
                auth.sweep().await;
            }
        });
    }
}

/// Answers `Err(TooSoon)` when `limiter` says this address asks too often.
pub(crate) fn limit(limiter: &WindowLimiter, client: Client) -> Result<(), ApiError> {
    limiter.check(client.ip, Instant::now()).map_err(too_soon)
}

/// Ask again after `wait`.
pub(crate) fn too_soon(wait: Duration) -> ApiError {
    ApiError::TooSoon {
        retry_after: wait.as_secs(),
    }
}

/// The database didn't do it.
impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        warn!("database: {e}");
        ApiError::Server
    }
}

impl From<CodeError> for ApiError {
    fn from(e: CodeError) -> Self {
        match e {
            CodeError::TooSoon(s) => ApiError::TooSoon {
                retry_after: s.max(0) as u64,
            },
            CodeError::Expired => ApiError::Expired,
            CodeError::Wrong { left } => ApiError::WrongCode {
                attempts_left: left,
            },
            CodeError::Db => ApiError::Server,
        }
    }
}

impl From<NameError> for ApiError {
    fn from(e: NameError) -> Self {
        match e {
            NameError::Invalid => ApiError::BadName,
            NameError::Taken => ApiError::Taken,
            NameError::Db => ApiError::Server,
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The session token from the request's cookies.
pub fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
        .map(str::to_string)
}

fn cookie(value: &str, max_age: i64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={value}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Strict{secure}"
    ))
    .expect("cookie is ASCII")
}

/// `reply` with the session cookie set (or cleared, with an empty token).
fn with_cookie(mut res: Response, token: &str, max_age: i64, client: Client) -> Response {
    res.headers_mut()
        .insert(header::SET_COOKIE, cookie(token, max_age, client.https));
    res
}

fn ok() -> Response {
    reply(StatusCode::OK, json!({ "ok": true }))
}

fn account_json(enabled: bool, account: Option<&Account>) -> Value {
    json!({
        "enabled": enabled,
        "signed_in": account.is_some(),
        "name": account.and_then(|a| a.name.clone()),
        "progress_m": account.map(|a| a.progress_m),
        "unseats": account.map(|a| a.tally.unseats),
        "falls": account.map(|a| a.tally.falls),
        "created_at": account.map(|a| a.created_at),
        "shown_on_airace": account.is_some_and(|a| a.shown_on_airace),
        "settings": account
            .and_then(|a| a.settings.as_deref())
            .and_then(|s| serde_json::from_str::<Value>(s).ok()),
    })
}

/// [`account_json`] with the account's `places` on the leaderboards.
async fn account_with_places(app: &AppState, account: Option<&Account>) -> accounts::Result<Value> {
    let mut body = account_json(app.auth.mailer.enabled(), account);
    if let Some(id) = account.map(|a| a.id) {
        body["places"] = json!(app.auth.accounts.places(id).await?);
    }
    Ok(body)
}

#[derive(Deserialize)]
pub struct StartBody {
    email: String,
}

pub async fn start(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> Result<Response, ApiError> {
    let auth = &app.auth;
    if !auth.mailer.enabled() {
        return Err(ApiError::Disabled);
    }
    let email = normalize_email(&body.email).ok_or(ApiError::BadEmail)?;
    limit(&auth.emails_per_ip, client)?;
    auth.may_email(&email, Instant::now())?;
    let code = auth.accounts.start_code(&email, now()).await?;
    let site = app.sites.of(&headers);
    let other = app.sites.other(&headers).map(|s| app.sites.host(s));
    let (subject, text) = sign_in_email(&code, site, other);
    match auth.mailer.send(site, &email, &subject, &text).await {
        Ok(()) => {
            info!("sign-in code sent");
            Ok(ok())
        }
        Err(MailError::BadAddress) => Err(ApiError::BadEmail),
        Err(_) => Err(ApiError::MailFailed),
    }
}

/// The sign-in email of `site` (`other`: the other site's host name, if there
/// is one: the same account works there).
fn sign_in_email(code: &str, site: Site, other: Option<&str>) -> (String, String) {
    let name = match site {
        Site::Game => "Globe Gallop",
        Site::Airace => "airace.fun",
    };
    let subject = format!("{code} is your {name} code");
    let both = other.map_or(String::new(), |o| {
        format!("The same account works on {o}.\n\n")
    });
    let text = format!(
        "Your sign-in code is {code}.\n\n\
         It works for {} minutes. If you didn't ask for it, ignore this email: \
         nobody can sign in without the code.\n\n\
         {both}{name} does not keep your email address.\n",
        CODE_TTL_S / 60
    );
    (subject, text)
}

#[derive(Deserialize)]
pub struct VerifyBody {
    email: String,
    code: String,
}

pub async fn verify(
    State(app): State<AppState>,
    client: Client,
    Json(body): Json<VerifyBody>,
) -> Result<Response, ApiError> {
    let email = normalize_email(&body.email).ok_or(ApiError::BadEmail)?;
    limit(&app.auth.verifies_per_ip, client)?;
    let accounts = &app.auth.accounts;
    let signed = accounts.verify_code(&email, &body.code, now()).await?;
    if signed.created {
        info!(account = signed.account.id, "account created");
    }
    let body = account_with_places(&app, Some(&signed.account)).await?;
    let res = reply(StatusCode::OK, body);
    Ok(with_cookie(res, &signed.token, SESSION_TTL_S, client))
}

/// Who is signed in here, and the other site's address (`other_site`: the
/// hand-off page there brings the account over; null: there is only one).
pub async fn me(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
    account: Option<SignedIn>,
) -> Result<Response, ApiError> {
    let account = account.map(|SignedIn(a)| a);
    let mut body = account_with_places(&app, account.as_ref()).await?;
    let other = app.sites.other(&headers);
    body["other_site"] = other
        .map(|site| app.sites.origin(site, &headers, client.https))
        .into();
    Ok(reply(StatusCode::OK, body))
}

/// `POST /auth/handoff/start`: a link that signs this account in on the
/// other site, once, within a minute.
pub async fn start_handoff(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
    SignedIn(account): SignedIn,
) -> Result<Response, ApiError> {
    limit(&app.auth.handoffs_per_ip, client)?;
    let other = app.sites.other(&headers).ok_or(ApiError::NotFound)?;
    let host = app.sites.host(other);
    let token = app
        .auth
        .accounts
        .start_handoff(account.id, host, now())
        .await?;
    let origin = app.sites.origin(other, &headers, client.https);
    // In the fragment: never sent to a server, so in no log.
    let url = format!("{origin}/handoff/#token={token}");
    Ok(reply(StatusCode::OK, json!({ "url": url })))
}

#[derive(Deserialize)]
pub struct HandoffBody {
    token: String,
}

/// `POST /auth/handoff {token}`: signs in with a token the other site made
/// for this one.
pub async fn take_handoff(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<HandoffBody>,
) -> Result<Response, ApiError> {
    limit(&app.auth.verifies_per_ip, client)?;
    let host = app.sites.host(app.sites.of(&headers));
    let taken = app.auth.accounts.take_handoff(&body.token, host, now());
    let signed = taken.await?.ok_or(ApiError::HandoffExpired)?;
    info!(account = signed.account.id, "signed in from the other site");
    let body = account_with_places(&app, Some(&signed.account)).await?;
    let res = reply(StatusCode::OK, body);
    Ok(with_cookie(res, &signed.token, SESSION_TTL_S, client))
}

pub async fn logout(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(token) = session_token(&headers) {
        app.auth.accounts.end_session(&token).await?;
    }
    Ok(signed_out(&app, client))
}

/// Signs the account out on every device, this one too.
pub async fn logout_everywhere(
    State(app): State<AppState>,
    client: Client,
    SignedIn(account): SignedIn,
) -> Result<Response, ApiError> {
    app.auth.accounts.end_all_sessions(account.id).await?;
    Ok(signed_out(&app, client))
}

fn signed_out(app: &AppState, client: Client) -> Response {
    let res = reply(
        StatusCode::OK,
        account_json(app.auth.mailer.enabled(), None),
    );
    with_cookie(res, "", 0, client)
}

#[derive(Deserialize)]
pub struct NameBody {
    name: String,
}

/// Locks a display name to the signed-in account.
pub async fn set_name(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<NameBody>,
) -> Result<Response, ApiError> {
    let accounts = &app.auth.accounts;
    let name = accounts.set_name(account.id, &body.name).await?;
    app.auth.featured.forget_records();
    Ok(reply(StatusCode::OK, json!({ "name": name })))
}

#[derive(Deserialize)]
pub struct SettingsBody {
    settings: Value,
}

/// Saves the client's settings (key bindings, ...) to the account. The
/// server only checks that they are a small JSON object.
pub async fn set_settings(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<SettingsBody>,
) -> Result<Response, ApiError> {
    if !body.settings.is_object() {
        return Err(ApiError::BadSettings);
    }
    let text = body.settings.to_string();
    if text.len() > MAX_SETTINGS_BYTES {
        return Err(ApiError::TooBig);
    }
    if app.auth.accounts.set_settings(account.id, &text).await? {
        Ok(ok())
    } else {
        Err(ApiError::Server)
    }
}

/// Deletes the signed-in account: its name, settings and sessions.
pub async fn delete_account(
    State(app): State<AppState>,
    client: Client,
    SignedIn(account): SignedIn,
) -> Result<Response, ApiError> {
    app.auth.accounts.delete_account(account.id).await?;
    app.auth.featured.forget_records();
    app.game.show_in_featured(account.id, None).await;
    info!(account = account.id, "account deleted");
    Ok(signed_out(&app, client))
}

#[derive(Deserialize)]
pub struct BoardQuery {
    by: Option<BoardBy>,
    period: Option<Period>,
    page: Option<u32>,
}

/// A page of the leaderboard (see [`Accounts::leaderboard`]): `{page, pages,
/// rows: [{rank, name, progress_m, unseats, falls}], you}`.
pub async fn leaderboard(
    State(app): State<AppState>,
    client: Client,
    me: Option<SignedIn>,
    Query(q): Query<BoardQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let me = me.map(|SignedIn(a)| a.id);
    let by = q.by.unwrap_or(BoardBy::Km);
    let period = q.period.unwrap_or(Period::All);
    let page = q.page.unwrap_or(1);
    let accounts = &app.auth.accounts;
    let board = accounts.leaderboard(by, period, page, me, now()).await?;
    Ok(reply(StatusCode::OK, json!(board)))
}

/// `{riders, progress_m}` over all accounts, for the About page.
pub async fn totals(State(app): State<AppState>) -> Result<Response, ApiError> {
    let t = app.auth.totals().await?;
    Ok(reply(
        StatusCode::OK,
        json!({ "riders": t.riders, "progress_m": t.progress_m }),
    ))
}

#[derive(Deserialize)]
pub struct NameQuery {
    name: String,
}

/// Whether a name may be used: `{valid, locked}` (`locked`: someone else
/// holds it; your own locked name is fine).
pub async fn check_name(
    State(app): State<AppState>,
    client: Client,
    me: Option<SignedIn>,
    Query(q): Query<NameQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.name_checks_per_ip, client)?;
    let Some(name) = clean_name(&q.name) else {
        return Ok(reply(
            StatusCode::OK,
            json!({ "valid": false, "locked": false }),
        ));
    };
    let me = me.map(|SignedIn(a)| a.id);
    let owner = app.auth.accounts.name_owner(&name).await?;
    let locked = owner.is_some() && owner != me;
    Ok(reply(
        StatusCode::OK,
        json!({ "valid": true, "locked": locked }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn auth() -> Auth {
        Auth::new(
            crate::test_db::accounts().await,
            Mailer::memory().0,
            crate::stable::repository(),
        )
    }

    #[tokio::test]
    async fn one_inbox_gets_one_email_a_minute_and_five_an_hour() {
        let auth = auth().await;
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        assert!(auth.may_email("ada@example.org", at(0)).is_ok());
        // Another spelling of the same inbox has to wait too.
        assert!(auth.may_email("ada+1@example.org", at(1)).is_err());
        assert!(auth.may_email("bob@example.org", at(1)).is_ok());
        // Asking too soon didn't use up any of the hour's five.
        for k in 1..5 {
            let email = format!("ada+{k}@example.org");
            assert!(auth.may_email(&email, at(k * 60)).is_ok(), "{k}");
        }
        assert!(auth.may_email("ada@example.org", at(600)).is_err());
        assert!(auth.may_email("ada@example.org", at(3600)).is_ok());
    }

    #[tokio::test]
    async fn the_server_sends_so_many_emails_an_hour_at_most() {
        let auth = auth().await;
        let t = Instant::now();
        for k in 0..EMAILS_PER_HOUR {
            assert!(auth.may_email(&format!("a{k}@example.org"), t).is_ok());
        }
        assert!(auth.may_email("ada@example.org", t).is_err());
        assert!(auth.may_email("bob@example.org", t + HOUR).is_ok());
    }
}
