//! Globe Gallop server: static client files plus the multiplayer WebSocket.

pub mod accounts;
pub mod api_error;
pub mod auth;
pub mod bets;
pub mod clock;
pub mod compress;
pub mod config;
pub mod connection;
pub mod database;
pub mod featured;
mod fresh;
pub mod game;
pub mod game_task;
pub mod handover;
pub mod limits;
pub mod locks;
pub mod mail;
pub mod odds;
pub mod race_run;
pub mod records;
pub mod request;
pub mod rooms;
pub mod saves;
pub mod serve;
pub mod sites;
pub mod stable;
pub mod stats;
mod summary;
pub mod sw;
#[doc(hidden)]
pub mod test_db;
#[cfg(test)]
mod test_races;

use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::services::ServeDir;
use tower_http::set_header::{SetResponseHeader, SetResponseHeaderLayer};

use crate::api_error::ApiError;
use crate::auth::Auth;
use crate::config::Config;
use crate::request::Client;
use crate::sites::Sites;
pub use game_task::{GameHandle, spawn_game};
use limits::{ConnectionLimiter, WindowLimiter, from_our_page};

/// Per address, in [`RACE_TRIES_PER`]: wrong race codes, and new race rooms.
const WRONG_CODES_PER_IP: usize = 30;
const NEW_RACES_PER_IP: usize = 20;
const RACE_TRIES_PER: Duration = Duration::from_secs(600);

/// Per address: requests a minute to the API and `/sw.js` together, whatever
/// they ask (a page in the lobby makes about 15).
const REQUESTS_PER_IP_MINUTE: usize = 300;
/// New game connections a minute, for each one an address may have open
/// (`MAX_CONNECTIONS_PER_IP`): as often as a client tries to get back.
const NEW_CONNECTIONS_PER_MINUTE: usize = 30;
const MINUTE: Duration = Duration::from_secs(60);
/// An API request must be read and answered within this time.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// `/healthz` fails when the game loop hasn't finished a tick for this long.
pub const HEALTHY_TICK_AGE: Duration = Duration::from_secs(1);

/// What pages may load and do: only files from this server, WebAssembly
/// (`wasm-unsafe-eval`: compiling the game's WASM, nothing else), canvas
/// pictures (`data:`/`blob:`), the game connection (`connect-src 'self'`
/// covers `ws(s)://` on the same host), and inside a frame only on the same
/// site (airace.fun's front page shows the race on now in the game's page,
/// M30 E3), never another's. No inline scripts or styles anywhere in the client.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; \
    script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self'; \
    img-src 'self' data: blob:; \
    connect-src 'self'; \
    worker-src 'self'; \
    object-src 'none'; \
    base-uri 'none'; \
    form-action 'self'; \
    frame-ancestors 'self'";

/// Headers on every response (HSTS comes from Caddy, which owns HTTPS).
pub const SECURITY_HEADERS: [(&str, &str); 7] = [
    ("content-security-policy", CONTENT_SECURITY_POLICY),
    ("x-content-type-options", "nosniff"),
    ("x-frame-options", "SAMEORIGIN"),
    ("referrer-policy", "no-referrer"),
    // Another site can neither hold on to our window nor load our files.
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
    (
        "permissions-policy",
        "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
    ),
];

/// `/ws` is the game connection, `/healthz` the health check, `/riders` who
/// is in the game (the watch search), `/races` the open race rooms,
/// `/featured` the featured race's schedule and seats (see [`featured`]), `/bets`
/// play money and bets on it (see [`bets`]), `/auth`,
/// `/account` and `/names` the sign-in API and `/leaderboard` and `/totals`
/// (the About page) the numbers kept for them (see [`auth`]), `/sw.js` the
/// service worker (see [`sw`]); everything else is served from `client_dir`,
/// compressed (see [`compress`]). An
/// address may ask the API only so often ([`limit_requests`]). Every
/// response carries [`SECURITY_HEADERS`]; a handler that panics answers 500
/// instead of dropping the connection. Serve it with
/// `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn app(game: GameHandle, auth: Arc<Auth>, config: &Config) -> Router {
    let state = AppState::new(game, auth, config);
    let api = Router::new()
        .route("/riders", get(riders))
        .route("/races", get(races))
        .route("/auth/start", post(auth::start))
        .route("/auth/verify", post(auth::verify))
        .route("/auth/me", get(auth::me))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/logout-everywhere", post(auth::logout_everywhere))
        .route("/auth/handoff/start", post(auth::start_handoff))
        .route("/auth/handoff", post(auth::take_handoff))
        .route("/account/name", post(auth::set_name))
        .route("/account/settings", put(auth::set_settings))
        .route("/account", delete(auth::delete_account))
        .route("/names/check", get(auth::check_name))
        .route("/totals", get(auth::totals))
        .route("/leaderboard", get(auth::leaderboard))
        .route("/featured", get(featured::schedule))
        .route("/featured/past", get(featured::past))
        .route("/featured/replay", get(featured::replay))
        .route("/featured/summaries", get(featured::summaries))
        .route("/featured/recording", get(featured::recording))
        .route("/featured/seat", post(featured::take_seat))
        .route("/featured/give-up", post(featured::give_up))
        .route("/featured/consent", post(featured::consent))
        .route("/featured/records", delete(featured::delete_records))
        .route("/bets", get(bets::mine).post(bets::place))
        .route("/bets/odds", get(bets::race_odds))
        .route("/bets/quote", post(bets::quote))
        .route("/records/horse", get(records::horse))
        .route("/records/person", get(records::person))
        // Sign-in requests are tiny.
        .layer(DefaultBodyLimit::max(4096))
        .with_state(state.clone())
        .merge(
            Router::new()
                .route("/sw.js", get(sw::serve))
                .with_state(sw::Worker::new(&config.client_dir)),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_requests,
        ));
    let mut router = Router::new()
        .route("/ws", get(connection::ws_handler))
        .route("/healthz", get(healthz))
        .with_state(state)
        .merge(api)
        // `no-cache`: browsers keep the files but ask (If-Modified-Since)
        // before using them, so a rebuilt client is picked up at once.
        // Heuristic caching could otherwise pair a new page with an old
        // WASM build, which the server answers with UpdateRequired.
        .fallback_service(
            Router::new()
                .fallback_service(SetResponseHeader::overriding(
                    ServeDir::new(&config.client_dir),
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("no-cache"),
                ))
                .layer(middleware::from_fn_with_state(
                    Arc::new(compress::Compressed::default()),
                    compress::gzip,
                )),
        )
        .layer(CatchPanicLayer::new());
    for (name, value) in SECURITY_HEADERS {
        router = router.layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        ));
    }
    router
}

/// Everything the HTTP handlers need.
#[derive(Clone)]
pub struct AppState {
    pub game: GameHandle,
    pub auth: Arc<Auth>,
    /// The game's site and airace.fun's (M30 C).
    pub sites: Arc<Sites>,
    connections: ConnectionLimiter,
    wrong_codes: Arc<WindowLimiter>,
    new_races: Arc<WindowLimiter>,
    requests: Arc<WindowLimiter>,
    /// None: no limit.
    new_connections: Option<Arc<WindowLimiter>>,
    max_idle: Option<Duration>,
    pub(crate) trusted_proxies: Arc<[IpAddr]>,
    allowed_origins: Arc<[String]>,
    max_inputs_per_s: u32,
}

impl AppState {
    pub fn new(game: GameHandle, auth: Arc<Auth>, config: &Config) -> Self {
        let per_ip = config.max_connections_per_ip as usize;
        let new_connections = WindowLimiter::new(per_ip * NEW_CONNECTIONS_PER_MINUTE, MINUTE);
        let max_idle = Duration::from_secs(config.max_idle_s.into());
        Self {
            game,
            auth,
            sites: Arc::new(Sites::new(&config.domain, &config.airace_domain)),
            connections: ConnectionLimiter::new(config.max_connections_per_ip),
            wrong_codes: Arc::new(WindowLimiter::new(WRONG_CODES_PER_IP, RACE_TRIES_PER)),
            new_races: Arc::new(WindowLimiter::new(NEW_RACES_PER_IP, RACE_TRIES_PER)),
            requests: Arc::new(WindowLimiter::new(REQUESTS_PER_IP_MINUTE, MINUTE)),
            new_connections: (per_ip != 0).then(|| Arc::new(new_connections)),
            max_idle: (!max_idle.is_zero()).then_some(max_idle),
            trusted_proxies: config.trusted_proxies.clone().into(),
            allowed_origins: config.allowed_origins.clone().into(),
            max_inputs_per_s: config.max_inputs_per_s,
        }
    }
}

/// Middleware around the API: [`REQUESTS_PER_IP_MINUTE`], changes only from
/// our own pages ([`from_our_page`]), and [`REQUEST_TIMEOUT`] for a client
/// that sends its request drop by drop.
async fn limit_requests(
    State(app): State<AppState>,
    client: Client,
    request: Request,
    next: Next,
) -> Response {
    if let Err(wait) = app.requests.check(client.ip, Instant::now()) {
        return auth::too_soon(wait).into_response();
    }
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    if !reads && !from_our_page(request.headers(), &app.allowed_origins) {
        return ApiError::WrongSite.into_response();
    }
    tokio::time::timeout(REQUEST_TIMEOUT, next.run(request))
        .await
        .unwrap_or_else(|_| ApiError::TooSlow.into_response())
}

/// Everyone in the game, for the watch search: `[{"id","name","bot"}]`,
/// at most a second old. Names are what every watcher sees anyway.
async fn riders(State(app): State<AppState>) -> impl IntoResponse {
    fresh_json(app.game.roster.get().to_string())
}

/// The open race rooms ([`rooms::Rooms::list_json`]), at most a second old.
async fn races(State(app): State<AppState>) -> impl IntoResponse {
    fresh_json(app.game.races.get().to_string())
}

/// A JSON answer no cache may keep.
fn fresh_json(json: String) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        json,
    )
}

/// The commit this server was built from (`GIT_COMMIT`, set in the image by
/// GitHub's build), or `dev`. `/healthz` and the start line show it.
pub fn version() -> &'static str {
    static VERSION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let commit: String = std::env::var("GIT_COMMIT")
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(64)
            .collect();
        if commit.is_empty() {
            "dev".into()
        } else {
            commit
        }
    });
    &VERSION
}

/// 200 while the game loop ticks, 503 when it has stalled. The body also
/// tells clients whether there is room to join, and which version runs.
async fn healthz(State(app): State<AppState>) -> impl IntoResponse {
    let stats = &app.game.stats;
    let ok = stats.since_last_tick() <= HEALTHY_TICK_AGE;
    let status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = format!(
        r#"{{"ok":{ok},"players":{},"max_players":{},"version":"{}"}}"#,
        stats.players(),
        stats.max_players(),
        version()
    );
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
}
