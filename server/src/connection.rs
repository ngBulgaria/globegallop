//! One WebSocket connection (`/ws`): checks at the door, the handshake
//! (`Hello` → `Welcome`, or `RoomWelcome` for a race room), then the
//! connection's loop: inputs and room actions to the game task
//! ([`crate::game_task`]), snapshots and rooms back, pings both ways.

use std::net::IpAddr;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use gallop_shared::protocol::{self, ClientMsg, Mode, NoRoom, PROTOCOL_VERSION, ServerMsg};
use gallop_shared::rider::Input;
use metrics::counter;
use tokio::sync::{mpsc, oneshot};
use tokio::time::MissedTickBehavior;
use tracing::{debug, info, warn};

use crate::AppState;
use crate::auth::{self, RiderAccount};
use crate::game_task::{Command, GameHandle};
use crate::limits::{RateLimiter, WindowLimiter, limit_key, origin_allowed};
use crate::request::Client;
use crate::stats::Stats;

/// A client must say hello within this time.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Messages queued per client; a slower client skips snapshots instead.
/// Connection tasks encode them, so encoding runs in parallel, off the game task.
const OUTBOX: usize = 8;
/// Largest message or frame accepted from a client. Real ones are < 40 bytes.
pub const MAX_CLIENT_MESSAGE_BYTES: usize = 1024;
/// `Ping` messages answered per second (each costs a reply); the connection
/// test page sends one a second. Its own budget, so pings never take inputs' place.
const PINGS_PER_S: u32 = 5;
/// Messages of any kind taken per second, also broken, text and ping frames,
/// which nothing else counts; a connection over it is closed. Far above a real
/// client's 20 or so, with room for all a stalled line held back
/// ([`IDLE_TIMEOUT`]) arriving at once.
const MESSAGES_PER_S: u32 = 400;
/// Race room actions taken per second.
const ROOM_ACTIONS_PER_S: u32 = 5;
/// WebSocket ping interval, for round-trip times and dead-connection checks.
const HEARTBEAT: Duration = Duration::from_secs(2);
/// A connection that sends nothing (not even pongs) this long is dropped.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// A message must be on its way within this time: a client that stops
/// reading would otherwise keep its place for ever.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Spectators do nothing for longer than players: so many times the limit.
const WATCH_IDLE: u32 = 6;
/// Close code when nobody did anything for `MAX_IDLE_S`. The client rides on
/// offline and offers to come back.
pub const CLOSE_IDLE: u16 = 4002;
/// Close code when a newer connection with the same session took the rider
/// (e.g. a duplicated browser tab). The client must not reconnect on it.
pub const CLOSE_REPLACED: u16 = 4001;

/// `GET /ws`: refuses other sites' pages and addresses over their
/// connection cap, then upgrades. The session cookie (signed in) comes with
/// the handshake. `/ws?tv` is the broadcast on airace.fun's front page: always
/// a guest, so it only watches, whoever is signed in there (a seat in the
/// race is ridden from the game's own page).
pub async fn ws_handler(
    ws: WebSocketUpgrade,
    RawQuery(query): RawQuery,
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> Response {
    if !origin_allowed(&headers, &app.allowed_origins) {
        counter!("gallop_connections_refused_total", "reason" => "origin").increment(1);
        debug!("game connection from another site refused");
        return (StatusCode::FORBIDDEN, "not from this site").into_response();
    }
    let now = Instant::now();
    let often = |l: &WindowLimiter| l.check(client.ip, now).is_err();
    if app.new_connections.as_deref().is_some_and(often) {
        counter!("gallop_connections_refused_total", "reason" => "rate").increment(1);
        debug!("too many new connections from one address");
        return (StatusCode::TOO_MANY_REQUESTS, "too many connections").into_response();
    }
    let broadcast = query.as_deref() == Some("tv");
    let account_token = auth::session_token(&headers).filter(|_| !broadcast);
    let Some(slot) = app.connections.acquire(client.ip) else {
        counter!("gallop_connections_refused_total", "reason" => "per_ip").increment(1);
        debug!("too many connections from one address");
        return (StatusCode::TOO_MANY_REQUESTS, "too many connections").into_response();
    };
    ws.max_message_size(MAX_CLIENT_MESSAGE_BYTES)
        .max_frame_size(MAX_CLIENT_MESSAGE_BYTES)
        .on_upgrade(move |mut socket| async move {
            if let Some(session) =
                handshake(&mut socket, &app, account_token, limit_key(client.ip)).await
            {
                serve(socket, &app, session).await;
            }
            drop(slot);
        })
}

/// What a connection takes part as.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    /// With this rider on the endless road.
    Rider(u32),
    Spectator,
    /// In a race room, and in its race while one is on.
    Room,
}

/// A connection the game took in, with its message queue.
struct Session {
    role: Role,
    conn: u64,
    outbox: mpsc::Receiver<ServerMsg>,
}

impl Session {
    /// What the game task is told when this connection ends.
    fn leave(&self) -> Command {
        let conn = self.conn;
        match self.role {
            Role::Rider(id) => Command::Leave { id, conn },
            Role::Spectator => Command::Unwatch { conn },
            Role::Room => Command::DropRoom { conn },
        }
    }
}

/// `Hello` → `Welcome` (or `UpdateRequired` for an older client, or
/// `ServerFull`). Players get their name and account looked up; the game
/// task admits them.
async fn handshake(
    socket: &mut WebSocket,
    app: &AppState,
    account_token: Option<String>,
    address: IpAddr,
) -> Option<Session> {
    let game = &app.game;
    let stats = &game.stats;
    // Read the version first: older clients' Hello may not decode.
    let Ok(Some(hello)) = tokio::time::timeout(HELLO_TIMEOUT, next_binary(socket)).await else {
        return None;
    };
    match protocol::hello_protocol(&hello) {
        Some(PROTOCOL_VERSION) => {}
        Some(old) => {
            info!(client = old, "outdated client told to update");
            let msg = ServerMsg::UpdateRequired {
                server_protocol: PROTOCOL_VERSION,
            };
            let _ = send(socket, &msg, stats).await;
            return None;
        }
        None => return None,
    }
    let Ok(ClientMsg::Hello {
        session_token,
        name,
        mode,
        ..
    }) = protocol::decode(&hello)
    else {
        return None;
    };
    // A signed-in player's locked name; else the typed one if allowed;
    // else none (a made-up name). Signed in: the account and its progress.
    let watch = mode == Mode::Watch;
    let rider = if watch {
        RiderAccount {
            name: None,
            account: None,
            shown: false,
        }
    } else {
        match app.auth.rider(account_token, name).await {
            Ok(rider) => rider,
            // The client rides offline (or keeps reconnecting) meanwhile.
            Err(e) => {
                warn!("signed-in player not let in, no database: {e}");
                return None;
            }
        }
    };

    let conn = game.next_conn.fetch_add(1, Relaxed);
    let (tx, outbox) = mpsc::channel(OUTBOX);
    if matches!(mode, Mode::CreateRace | Mode::JoinRace(_)) {
        let enter = RoomRequest {
            mode,
            token: session_token,
            rider,
            address,
        };
        return enter_room(socket, app, enter, conn, tx, outbox).await;
    }
    let (reply, welcome) = oneshot::channel();
    let join = Command::Join {
        token: session_token,
        name: rider.name,
        account: rider.account,
        address,
        watch,
        conn,
        outbox: tx,
        reply,
    };
    game.commands.send(join).await.ok()?;
    let Some(welcome) = answered(socket, welcome, stats).await? else {
        let _ = send(socket, &ServerMsg::ServerFull, stats).await;
        return None;
    };
    let role = if watch {
        Role::Spectator
    } else {
        Role::Rider(welcome.rider_id)
    };
    let session = Session { role, conn, outbox };
    welcomed(socket, app, session, ServerMsg::Welcome(welcome)).await
}

/// The game task's answer to a handshake. None: it has handed over to the
/// next server (an update), which the client is told.
async fn answered<T>(
    socket: &mut WebSocket,
    answer: oneshot::Receiver<T>,
    stats: &crate::stats::Stats,
) -> Option<T> {
    let answer = answer.await.ok();
    if answer.is_none() {
        let _ = send(socket, &ServerMsg::Updating, stats).await;
    }
    answer
}

/// Sends the handshake's last answer; if the client is gone already, the
/// game task is told right away.
async fn welcomed(
    socket: &mut WebSocket,
    app: &AppState,
    session: Session,
    welcome: ServerMsg,
) -> Option<Session> {
    if send(socket, &welcome, &app.game.stats).await.is_err() {
        let _ = app.game.commands.send(session.leave()).await;
        return None;
    }
    Some(session)
}

/// Who wants into which race room.
struct RoomRequest {
    mode: Mode,
    token: Option<protocol::SessionToken>,
    rider: RiderAccount,
    address: IpAddr,
}

/// The handshake for a race room: `RoomWelcome`, or why not (`NoRoom`,
/// `ServerFull`). Wrong codes and new rooms are counted per address, so
/// nobody finds private races by trying codes or takes all the rooms.
async fn enter_room(
    socket: &mut WebSocket,
    app: &AppState,
    request: RoomRequest,
    conn: u64,
    tx: mpsc::Sender<ServerMsg>,
    outbox: mpsc::Receiver<ServerMsg>,
) -> Option<Session> {
    let game = &app.game;
    let address = request.address;
    let now = Instant::now();
    let too_many = if request.mode == Mode::CreateRace {
        app.new_races.check(address, now).is_err()
    } else {
        app.wrong_codes.is_full(address, now)
    };
    if too_many {
        let _ = send(
            socket,
            &ServerMsg::NoRoom(NoRoom::TooManyTries),
            &game.stats,
        )
        .await;
        return None;
    }
    let (reply, answer) = oneshot::channel();
    let enter = Command::EnterRoom {
        mode: request.mode,
        token: request.token,
        name: request.rider.name,
        account: request.rider.account,
        shown: request.rider.shown,
        address,
        conn,
        outbox: tx,
        reply,
    };
    game.commands.send(enter).await.ok()?;
    let session = Session {
        role: Role::Room,
        conn,
        outbox,
    };
    match answered(socket, answer, &game.stats).await? {
        Ok(welcome) => welcomed(socket, app, session, ServerMsg::RoomWelcome(welcome)).await,
        Err(refusal) => {
            if refusal == ServerMsg::NoRoom(NoRoom::NoSuchRace) {
                let _ = app.wrong_codes.check(address, now);
            }
            let _ = send(socket, &refusal, &game.stats).await;
            None
        }
    }
}

/// The connection's life after the handshake: client messages in
/// (rate-limited; a flood ends it), snapshots and rooms out, WebSocket pings; then the game task is
/// told it left.
async fn serve(mut socket: WebSocket, app: &AppState, mut session: Session) {
    let game = &app.game;
    let stats = &game.stats;
    let mut messages = RateLimiter::new(MESSAGES_PER_S, Instant::now());
    let mut inputs = RateLimiter::new(app.max_inputs_per_s, Instant::now());
    let mut pings = RateLimiter::new(PINGS_PER_S, Instant::now());
    let mut room = RateLimiter::new(ROOM_ACTIONS_PER_S, Instant::now());
    let mut heartbeat = tokio::time::interval(HEARTBEAT);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    let mut idle = Idle::new(app.max_idle, session.role, last_heard);
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                last_heard = Instant::now();
                if !messages.allow(last_heard) {
                    counter!("gallop_connections_flooding_total").increment(1);
                    debug!(conn = session.conn, "too many messages, dropping");
                    break;
                }
                match incoming {
                    Some(Ok(Message::Binary(bytes))) => {
                        let Ok(msg) = protocol::decode::<ClientMsg>(&bytes) else { continue };
                        idle.heard(&msg, last_heard);
                        let limits = Limits {
                            inputs: &mut inputs,
                            pings: &mut pings,
                            room: &mut room,
                            now: last_heard,
                        };
                        if let Some(reply) = handle_message(msg, &session, game, limits)
                            && send(&mut socket, &reply, stats).await.is_err()
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Pong(payload))) => {
                        if let Ok(sent) = <[u8; 8]>::try_from(&payload[..]) {
                            let sent = u64::from_le_bytes(sent);
                            stats.rtt(Duration::from_micros(stats.now_us().saturating_sub(sent)));
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {} // text and ping frames
                }
            },
            outgoing = session.outbox.recv() => match outgoing {
                Some(ServerMsg::Snapshot(snap)) => {
                    let Ok(bytes) = protocol::encode(&ServerMsg::Snapshot(snap)) else { continue };
                    stats.snapshot_sent(bytes.len());
                    if send_frame(&mut socket, Message::Binary(bytes.into())).await.is_err() {
                        break;
                    }
                }
                Some(msg) => {
                    let last = matches!(msg, ServerMsg::NoRoom(_) | ServerMsg::Updating);
                    if send(&mut socket, &msg, stats).await.is_err() || last {
                        break;
                    }
                }
                // The game dropped us: another connection took over this
                // rider (or place in a room).
                None => {
                    close(&mut socket, CLOSE_REPLACED, "replaced").await;
                    break;
                }
            },
            _ = heartbeat.tick() => {
                if last_heard.elapsed() > IDLE_TIMEOUT {
                    debug!(conn = session.conn, "connection idle, dropping");
                    break;
                }
                if idle.too_long(Instant::now()) {
                    info!("nobody at the controls for a long time, connection closed");
                    close(&mut socket, CLOSE_IDLE, "idle").await;
                    break;
                }
                let ping = stats.now_us().to_le_bytes().to_vec();
                if send_frame(&mut socket, Message::Ping(ping.into())).await.is_err() {
                    break;
                }
            }
        }
    }
    let _ = game.commands.send(session.leave()).await;
}

/// Is anybody there? Their inputs keep coming 20 times a second either way,
/// so only a change counts: a button, or steering another way.
struct Idle {
    /// None: no limit (race rooms have their own).
    max: Option<Duration>,
    input: Input,
    since: Instant,
}

impl Idle {
    fn new(max: Option<Duration>, role: Role, now: Instant) -> Self {
        Self {
            max: match role {
                Role::Rider(_) => max,
                Role::Spectator => max.map(|m| m * WATCH_IDLE),
                Role::Room => None,
            },
            input: Input::default(),
            since: now,
        }
    }

    fn heard(&mut self, msg: &ClientMsg, now: Instant) {
        let active = match msg {
            ClientMsg::Input { input, .. } => std::mem::replace(&mut self.input, *input) != *input,
            ClientMsg::Watch { .. } => true,
            _ => false,
        };
        if active {
            self.since = now;
        }
    }

    fn too_long(&self, now: Instant) -> bool {
        (self.max).is_some_and(|max| now.saturating_duration_since(self.since) >= max)
    }
}

/// The connection's rate limits, and when the message came in.
struct Limits<'a> {
    inputs: &'a mut RateLimiter,
    pings: &'a mut RateLimiter,
    room: &'a mut RateLimiter,
    now: Instant,
}

/// One client message: inputs (players, racers), picks (spectators, racers
/// who finished) and race room
/// actions go to the game task, within their budgets; a `Ping` gets a `Pong`
/// to send back, within its own. Anything else is ignored.
fn handle_message(
    msg: ClientMsg,
    session: &Session,
    game: &GameHandle,
    limits: Limits,
) -> Option<ServerMsg> {
    let stats = &game.stats;
    let conn = session.conn;
    match (msg, session.role) {
        (ClientMsg::Input { seq, input, target }, Role::Rider(_) | Role::Room) => {
            if limits.inputs.allow(limits.now) {
                stats.input_accepted();
                // Never block the connection on a busy game loop.
                let cmd = match session.role {
                    Role::Rider(id) => Command::Input {
                        id,
                        conn,
                        seq,
                        input,
                        target,
                    },
                    _ => Command::RaceInput {
                        conn,
                        seq,
                        input,
                        target,
                    },
                };
                let _ = game.commands.try_send(cmd);
            } else {
                stats.input_dropped();
            }
            None
        }
        (ClientMsg::Room(action), Role::Room) => {
            if limits.room.allow(limits.now) {
                let _ = game.commands.try_send(Command::Room { conn, action });
            }
            None
        }
        (ClientMsg::Watch { pick }, Role::Spectator | Role::Room) => {
            if limits.inputs.allow(limits.now) {
                let _ = game.commands.try_send(Command::Pick { conn, pick });
            }
            None
        }
        (
            ClientMsg::Ping {
                seq,
                client_time_ms,
            },
            _,
        ) if limits.pings.allow(limits.now) => Some(ServerMsg::Pong {
            seq,
            client_time_ms,
        }),
        _ => None,
    }
}

/// Next binary message, or `None` when the socket closes.
async fn next_binary(socket: &mut WebSocket) -> Option<Vec<u8>> {
    loop {
        match socket.recv().await? {
            Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

async fn send(socket: &mut WebSocket, msg: &ServerMsg, stats: &Stats) -> Result<(), ()> {
    let bytes = protocol::encode(msg).map_err(|_| ())?;
    stats.sent(bytes.len());
    send_frame(socket, Message::Binary(bytes.into())).await
}

/// `Err`: the connection is gone, or took longer than [`SEND_TIMEOUT`].
async fn send_frame(socket: &mut WebSocket, frame: Message) -> Result<(), ()> {
    match tokio::time::timeout(SEND_TIMEOUT, socket.send(frame)).await {
        Ok(sent) => sent.map_err(|_| ()),
        Err(_) => {
            debug!("client stopped reading, dropping");
            Err(())
        }
    }
}

/// Ends the connection, telling the client why.
async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let reason = reason.into();
    let _ = send_frame(socket, Message::Close(Some(CloseFrame { code, reason }))).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(steer: i8, buttons: u8) -> ClientMsg {
        ClientMsg::Input {
            seq: 1,
            input: Input { steer, buttons },
            target: 0,
        }
    }

    #[test]
    fn only_doing_something_counts_as_being_there() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let max = Duration::from_secs(60);
        let mut rider = Idle::new(Some(max), Role::Rider(1), t);
        // The same input over and over, a key held down or none, is nobody.
        rider.heard(&input(0, 0), at(30));
        assert!(!rider.too_long(at(59)) && rider.too_long(at(60)));
        rider.heard(&input(50, 0), at(50));
        rider.heard(&input(50, 0), at(100));
        assert!(!rider.too_long(at(109)) && rider.too_long(at(110)));
        rider.heard(&input(50, Input::KICK), at(109));
        assert!(!rider.too_long(at(168)) && rider.too_long(at(169)));
    }

    #[test]
    fn spectators_may_sit_back_longer_and_race_rooms_have_their_own_limit() {
        let t = Instant::now();
        let max = Duration::from_secs(60);
        let watching = Idle::new(Some(max), Role::Spectator, t);
        assert!(!watching.too_long(t + 5 * max) && watching.too_long(t + 6 * max));
        assert!(!Idle::new(Some(max), Role::Room, t).too_long(t + 100 * max));
        assert!(!Idle::new(None, Role::Rider(1), t).too_long(t + 100 * max));
    }
}
