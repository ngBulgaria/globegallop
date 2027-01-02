//! End-to-end: a real server on a random port, real WebSocket clients.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};

use gallop_server::GameHandle;
use gallop_server::auth::Auth;
use gallop_server::config::Config;
use gallop_server::connection::CLOSE_IDLE;
use gallop_server::game::GameServer;
use gallop_server::mail::{Mail, Mailer};
use gallop_server::stable;
use gallop_server::test_db::TestDb;
use gallop_shared::net::NetClient;
use gallop_shared::protocol::{
    self, ClientMsg, Mode, NoRoom, PROTOCOL_VERSION, RaceStart, RoomAction, RoomView, RoomWelcome,
    ServerMsg, SessionToken, Snapshot, Welcome,
};
use gallop_shared::rider::Input;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn config(min_riders: usize) -> Config {
    Config {
        min_players_bots: min_riders as u32,
        client_dir: "/nonexistent".into(),
        metrics_addr: None,
        ..Config::default()
    }
}

struct Server {
    url: String,
    addr: SocketAddr,
    game: GameHandle,
    auth: Arc<Auth>,
    /// Emails the server sent (an in-memory mailer).
    inbox: Arc<Mutex<Vec<Mail>>>,
}

async fn start(config: Config) -> Server {
    start_on(&TestDb::new().await, config).await
}

async fn start_on(db: &TestDb, config: Config) -> Server {
    let (mailer, inbox) = Mailer::memory();
    let auth = Arc::new(Auth::new(db.accounts().await, mailer, stable::repository()));
    let game = gallop_server::spawn_game(GameServer::new(&config), &config, Some(auth.clone()));
    let app = gallop_server::app(game.clone(), auth.clone(), &config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let header_timeout = Duration::from_secs(config.header_timeout_s.into());
    tokio::spawn(gallop_server::serve::serve(
        listener,
        app,
        header_timeout,
        std::future::pending(),
    ));
    Server {
        url: format!("ws://{addr}/ws"),
        addr,
        game,
        auth,
        inbox,
    }
}

async fn start_server(min_riders: usize) -> String {
    start(config(min_riders)).await.url
}

fn hello(session_token: Option<SessionToken>) -> ClientMsg {
    ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token,
        name: None,
        mode: Mode::Endless,
    }
}

/// Connects and says hello; returns the server's first answer.
async fn handshake(url: &str, token: Option<SessionToken>) -> (Ws, ServerMsg) {
    let (mut ws, _) = connect_async(url).await.unwrap();
    send(&mut ws, &hello(token)).await;
    let reply = recv(&mut ws).await;
    (ws, reply)
}

async fn rejoin(url: &str, token: SessionToken) -> (Ws, Welcome) {
    match handshake(url, Some(token)).await {
        (ws, ServerMsg::Welcome(w)) => (ws, w),
        (_, other) => panic!("expected Welcome, got {other:?}"),
    }
}

/// Minimal HTTP GET; returns (status, body).
async fn http_get(addr: SocketAddr, path: &str) -> (u16, String) {
    let (status, _, body) = http(addr, "GET", path, None, None).await;
    (status, body)
}

/// Minimal HTTP request with an optional JSON body and session cookie;
/// returns (status, the session cookie it set if any, body).
async fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    json: Option<&str>,
    cookie: Option<&str>,
) -> (u16, Option<String>, String) {
    http_at(addr, "test", method, path, json, cookie).await
}

/// [`http`] to the site `host` (the `Host` header).
async fn http_at(
    addr: SocketAddr,
    host: &str,
    method: &str,
    path: &str,
    json: Option<&str>,
    cookie: Option<&str>,
) -> (u16, Option<String>, String) {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if let Some(token) = cookie {
        req += &format!("Cookie: other=1; gallop_account={token}\r\n");
    }
    let body = json.unwrap_or("");
    if json.is_some() {
        req += "Content-Type: application/json\r\n";
    }
    req += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut response = String::new();
    tcp.read_to_string(&mut response).await.unwrap();
    let status = response[9..12].parse().unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let set_cookie = head
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: gallop_account="))
        .map(|v| v.split(';').next().unwrap().to_string());
    // Chunked bodies: keep just the JSON object.
    let body = match (body.find('{'), body.rfind('}')) {
        (Some(a), Some(b)) => body[a..=b].to_string(),
        _ => body.to_string(),
    };
    (status, set_cookie, body)
}

async fn send_inputs(ws: &mut Ws, seqs: std::ops::RangeInclusive<u32>) {
    for seq in seqs {
        let input = Input::default();
        send(
            ws,
            &ClientMsg::Input {
                seq,
                input,
                target: 0,
            },
        )
        .await;
    }
}

async fn send(ws: &mut Ws, msg: &ClientMsg) {
    ws.send(Message::Binary(protocol::encode(msg).unwrap().into()))
        .await
        .unwrap();
}

async fn recv(ws: &mut Ws) -> ServerMsg {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timed out waiting for server")
            .expect("connection closed")
            .unwrap();
        if let Message::Binary(bytes) = msg {
            return protocol::decode(&bytes).unwrap();
        }
    }
}

async fn join(url: &str) -> (Ws, Welcome) {
    match handshake(url, None).await {
        (ws, ServerMsg::Welcome(w)) => (ws, w),
        (_, other) => panic!("expected Welcome, got {other:?}"),
    }
}

async fn next_snapshot(ws: &mut Ws) -> Snapshot {
    loop {
        if let ServerMsg::Snapshot(s) = recv(ws).await {
            return *s;
        }
    }
}

#[tokio::test]
async fn two_players_see_each_other() {
    let url = start_server(0).await;
    let (mut a, wa) = join(&url).await;
    let (mut b, wb) = join(&url).await;
    assert_ne!(wa.rider_id, wb.rider_id);
    assert_eq!((wa.world_seed, wa.tick_rate), (1, 20));

    // b spawned 20-40 m behind a, well inside the interest radius.
    let mut a_sees_b = false;
    let mut b_sees_a = false;
    let mut max_players = 0;
    // a's first snapshots may predate b's join, so look at several.
    for _ in 0..10 {
        let sa = next_snapshot(&mut a).await;
        let sb = next_snapshot(&mut b).await;
        assert_eq!(sa.you.id, wa.rider_id);
        max_players = max_players.max(sa.players);
        a_sees_b |= sa.riders.iter().any(|r| r.id == wb.rider_id);
        b_sees_a |= sb.riders.iter().any(|r| r.id == wa.rider_id);
    }
    assert!(a_sees_b && b_sees_a);
    assert_eq!(max_players, 2);
}

#[tokio::test]
async fn inputs_are_acknowledged_and_move_the_rider() {
    let url = start_server(0).await;
    let (mut ws, _) = join(&url).await;
    let start = next_snapshot(&mut ws).await.you.odometer;
    for seq in 1..=10 {
        send(
            &mut ws,
            &ClientMsg::Input {
                seq,
                input: Input::default(),
                target: 0,
            },
        )
        .await;
    }
    let mut last = next_snapshot(&mut ws).await;
    for _ in 0..30 {
        last = next_snapshot(&mut ws).await;
        if last.ack_seq >= 10 {
            break;
        }
    }
    assert!(last.ack_seq >= 10);
    assert!(last.you.odometer > start);
}

#[tokio::test]
async fn bots_fill_an_empty_world() {
    let url = start_server(6).await;
    let (mut ws, _) = join(&url).await;
    let snap = next_snapshot(&mut ws).await;
    assert_eq!(snap.players, 1);
    assert!(!snap.riders.is_empty(), "player should spawn near the bots");
}

#[tokio::test]
async fn old_clients_are_told_to_update() {
    let url = start_server(0).await;
    let (mut ws, _) = connect_async(&url).await.unwrap();
    send(
        &mut ws,
        &ClientMsg::Hello {
            protocol: PROTOCOL_VERSION + 1,
            session_token: None,
            name: None,
            mode: Mode::Endless,
        },
    )
    .await;
    assert_eq!(
        recv(&mut ws).await,
        ServerMsg::UpdateRequired {
            server_protocol: PROTOCOL_VERSION
        }
    );
}

#[tokio::test]
async fn v2_clients_are_told_to_update() {
    let url = start_server(0).await;
    let (mut ws, _) = connect_async(&url).await.unwrap();
    // A v2 Hello: variant 0, protocol 2, no token field.
    ws.send(Message::Binary(vec![0u8, 2].into())).await.unwrap();
    assert_eq!(
        recv(&mut ws).await,
        ServerMsg::UpdateRequired {
            server_protocol: PROTOCOL_VERSION
        }
    );
}

#[tokio::test]
async fn reconnect_within_grace_keeps_the_rider() {
    let url = start_server(0).await;
    let (mut ws, welcome) = join(&url).await;
    assert_eq!(welcome.world_id, 1);
    send_inputs(&mut ws, 1..=20).await;
    let mut odometer = 0.0;
    for _ in 0..40 {
        let snap = next_snapshot(&mut ws).await;
        odometer = snap.you.odometer;
        if snap.ack_seq >= 20 {
            break;
        }
    }
    assert!(odometer > 0.0);
    ws.close(None).await.unwrap();
    drop(ws);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let (mut ws, again) = rejoin(&url, welcome.session_token).await;
    assert_eq!(again.rider_id, welcome.rider_id);
    assert_eq!(again.session_token, welcome.session_token);
    let snap = next_snapshot(&mut ws).await;
    assert_eq!(snap.you.id, welcome.rider_id);
    assert!(snap.you.odometer >= odometer, "odometer kept");
    assert_eq!(snap.players, 1, "no second rider");
}

#[tokio::test]
async fn reconnect_after_grace_gets_a_new_rider() {
    let url = start(Config {
        reconnect_grace_s: 0.2,
        ..config(0)
    })
    .await
    .url;
    let (ws, welcome) = join(&url).await;
    drop(ws);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let (mut ws, again) = rejoin(&url, welcome.session_token).await;
    assert_ne!(again.rider_id, welcome.rider_id);
    assert_ne!(again.session_token, welcome.session_token);
    assert_eq!(next_snapshot(&mut ws).await.players, 1);
}

#[tokio::test]
async fn reconnect_takes_over_a_connection_that_has_not_dropped_yet() {
    let url = start_server(0).await;
    let (mut old, welcome) = join(&url).await;
    let (mut new, again) = rejoin(&url, welcome.session_token).await;
    assert_eq!(again.rider_id, welcome.rider_id);
    // The server closes the old connection, saying why.
    let close = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match old.next().await {
                Some(Ok(Message::Close(frame))) => break frame.map(|f| u16::from(f.code)),
                None | Some(Err(_)) => break None,
                Some(Ok(_)) => {}
            }
        }
    })
    .await
    .expect("old connection still open");
    assert_eq!(close, Some(gallop_server::connection::CLOSE_REPLACED));
    // The new one keeps getting snapshots for the same rider.
    for _ in 0..5 {
        assert_eq!(next_snapshot(&mut new).await.you.id, welcome.rider_id);
    }
}

#[tokio::test]
async fn full_world_answers_server_full() {
    let url = start(Config {
        max_players: 2,
        ..config(3)
    })
    .await
    .url;
    let (_a, _) = join(&url).await;
    let (_b, _) = join(&url).await;
    let (_c, reply) = handshake(&url, None).await;
    assert_eq!(reply, ServerMsg::ServerFull);
}

#[tokio::test]
async fn excess_inputs_are_dropped() {
    let server = start(Config {
        max_inputs_per_s: 30,
        ..config(0)
    })
    .await;
    let (mut ws, _) = join(&server.url).await;
    send_inputs(&mut ws, 1..=100).await;
    // Ping round trip: everything before it has been read by the server.
    send(
        &mut ws,
        &ClientMsg::Ping {
            seq: 1,
            client_time_ms: 0.0,
        },
    )
    .await;
    while !matches!(recv(&mut ws).await, ServerMsg::Pong { .. }) {}
    let dropped = server.game.stats.inputs_dropped();
    assert!((60..=70).contains(&dropped), "dropped {dropped}");
}

#[tokio::test]
async fn a_flood_of_any_messages_ends_the_connection() {
    let url = start_server(0).await;
    let (mut ws, _) = handshake(&url, None).await;
    // Text means nothing to the game and no other limit counts it. What a
    // line held back for ten seconds may all arrive at once...
    for _ in 0..200 {
        ws.send(Message::text("x")).await.unwrap();
    }
    let ping = ClientMsg::Ping {
        seq: 1,
        client_time_ms: 0.0,
    };
    send(&mut ws, &ping).await;
    while !matches!(recv(&mut ws).await, ServerMsg::Pong { .. }) {}
    // ...but a flood is cut off.
    let flood = async { while ws.send(Message::text("x")).await.is_ok() {} };
    (tokio::time::timeout(Duration::from_secs(5), flood).await).expect("still taking messages");
}

#[tokio::test]
async fn changes_asked_for_by_another_sites_page_are_refused() {
    let server = start(config(0)).await;
    let logout = async |origin: &str| {
        let mut tcp = TcpStream::connect(server.addr).await.unwrap();
        let req = format!(
            "POST /auth/logout HTTP/1.1\r\nHost: test\r\nOrigin: {origin}\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
        tcp.write_all(req.as_bytes()).await.unwrap();
        let mut response = String::new();
        tcp.read_to_string(&mut response).await.unwrap();
        response
    };
    assert!(logout("http://test").await.starts_with("HTTP/1.1 200"));
    let refused = logout("https://evil.example").await;
    assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
    assert!(refused.contains("wrong_site"), "{refused}");
}

#[tokio::test]
async fn connections_per_ip_are_capped() {
    let server = start(Config {
        max_connections_per_ip: 2,
        ..config(0)
    })
    .await;
    // Tests connect from 127.0.0.1, a trusted proxy, so X-Forwarded-For counts.
    let connect_as = |ip: &'static str| {
        let mut req = server.url.as_str().into_client_request().unwrap();
        req.headers_mut()
            .insert("x-forwarded-for", ip.parse().unwrap());
        connect_async(req)
    };
    let _a = connect_as("203.0.113.1").await.unwrap();
    let _b = connect_as("203.0.113.1").await.unwrap();
    let refused = connect_as("203.0.113.1").await;
    assert!(
        matches!(&refused, Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status() == 429),
        "{refused:?}"
    );
    let _other = connect_as("203.0.113.2").await.unwrap();
    // Closing one frees its place.
    drop(_a);
    tokio::time::sleep(Duration::from_millis(200)).await;
    connect_as("203.0.113.1").await.unwrap();
}

/// Comes in from address `ip` (tests connect from a trusted proxy), and is
/// answered.
async fn ask_from(url: &str, ip: &str, mode: Mode, token: Option<SessionToken>) -> (Ws, ServerMsg) {
    let mut req = url.into_client_request().unwrap();
    req.headers_mut()
        .insert("x-forwarded-for", ip.parse().unwrap());
    let (mut ws, _) = connect_async(req).await.unwrap();
    let hello = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: token,
        name: None,
        mode,
    };
    send(&mut ws, &hello).await;
    let answer = recv(&mut ws).await;
    (ws, answer)
}

#[tokio::test]
async fn joining_and_leaving_over_and_over_doesnt_fill_the_server() {
    let server = start(Config {
        max_players: 6,
        max_connections_per_ip: 2,
        ..config(0)
    })
    .await;
    let url = &server.url;
    let busy = "203.0.113.1";
    let (_friend, answer) = ask_from(url, "203.0.113.2", Mode::Endless, None).await;
    assert!(matches!(answer, ServerMsg::Welcome(_)), "{answer:?}");
    // Each of these leaves a rider (or a place in a race room) waiting 30 s.
    let mut last = None;
    for k in 0..12 {
        let mode = if k % 3 == 0 {
            Mode::CreateRace
        } else {
            Mode::Endless
        };
        let (mut ws, answer) = ask_from(url, busy, mode, None).await;
        match answer {
            ServerMsg::Welcome(w) => last = Some(w),
            ServerMsg::RoomWelcome(_) => {}
            other => panic!("{k}: {other:?}"),
        }
        ws.close(None).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (_, body) = http_get(server.addr, "/healthz").await;
    assert!(
        body.contains(r#""players":3"#),
        "the friend and two: {body}"
    );
    // Whoever dropped last still gets their rider back.
    let last = last.unwrap();
    let (_back, answer) = ask_from(url, busy, Mode::Endless, Some(last.session_token)).await;
    match answer {
        ServerMsg::Welcome(w) => assert_eq!(w.rider_id, last.rider_id),
        other => panic!("{other:?}"),
    }
}

/// The close code the server ends the connection with, within 10 s;
/// meanwhile the client sends `input` 20 times a second.
async fn closed_with(ws: &mut Ws, mut input: impl FnMut(u32) -> Input) -> Option<u16> {
    let mut every = tokio::time::interval(Duration::from_millis(50));
    for seq in 1..200 {
        every.tick().await;
        let msg = ClientMsg::Input {
            seq,
            input: input(seq),
            target: 0,
        };
        let sent = protocol::encode(&msg).unwrap();
        let _ = ws.send(Message::Binary(sent.into())).await;
        while let Ok(Some(frame)) = tokio::time::timeout(Duration::from_millis(1), ws.next()).await
        {
            match frame {
                Ok(Message::Close(Some(frame))) => return Some(frame.code.into()),
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        }
    }
    None
}

#[tokio::test]
async fn players_who_do_nothing_are_let_go() {
    let server = start(Config {
        max_idle_s: 3,
        ..config(0)
    })
    .await;
    let (mut idle, _) = join(&server.url).await;
    let (mut playing, _) = join(&server.url).await;
    let steering = |seq: u32| Input {
        steer: if (seq / 20).is_multiple_of(2) {
            20
        } else {
            -20
        },
        buttons: 0,
    };
    let (gone, there) = tokio::join!(
        closed_with(&mut idle, |_| Input::default()),
        closed_with(&mut playing, steering),
    );
    assert_eq!(gone, Some(CLOSE_IDLE));
    assert_eq!(there, None);
}

#[tokio::test]
async fn new_connections_are_limited_per_address() {
    let server = start(Config {
        max_connections_per_ip: 1,
        ..config(0)
    })
    .await;
    let connect = |ip: &'static str| {
        let mut req = server.url.as_str().into_client_request().unwrap();
        let headers = req.headers_mut();
        headers.insert("x-forwarded-for", ip.parse().unwrap());
        connect_async(req)
    };
    // One at a time, over and over: 30 a minute.
    let mut refused = 0;
    for _ in 0..60 {
        match connect("203.0.113.1").await {
            Ok((mut ws, _)) => ws.close(None).await.unwrap(),
            Err(_) => refused += 1,
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!((30..45).contains(&refused), "{refused} refused");
    connect("203.0.113.2").await.unwrap();
}

#[tokio::test]
async fn the_api_is_limited_per_address() {
    let server = start(config(0)).await;
    let mut answers = Vec::new();
    for k in 0..310 {
        let path = ["/auth/me", "/riders", "/races", "/sw.js"][k % 4];
        answers.push(http_get(server.addr, path).await);
    }
    assert!(answers[..300].iter().all(|(status, _)| *status != 429));
    for (status, body) in &answers[300..] {
        assert_eq!(*status, 429);
        assert!(body.contains("too_soon"), "{body}");
    }
    // Docker's health check comes from the same address.
    assert_eq!(http_get(server.addr, "/healthz").await.0, 200);
}

#[tokio::test]
async fn signing_out_everywhere_ends_every_session() {
    let server = start(config(0)).await;
    let a = sign_in(&server, "ada@example.org").await;
    let bob = sign_in(&server, "bob@example.org").await;
    let path = "/auth/logout-everywhere";
    assert_eq!(http(server.addr, "POST", path, None, None).await.0, 401);
    let (status, _, body) = http(server.addr, "POST", path, None, Some(&a)).await;
    assert_eq!(status, 200);
    assert!(body.contains(r#""signed_in":false"#), "{body}");
    let me = |token: String| async move {
        let (_, _, body) = http(server.addr, "GET", "/auth/me", None, Some(&token)).await;
        body.contains(r#""signed_in":true"#)
    };
    assert!(!me(a).await);
    assert!(me(bob).await);
}

#[tokio::test]
async fn a_crashed_game_loop_is_noticed() {
    let server = start(config(0)).await;
    let soon = Duration::from_millis(300);
    let running = tokio::time::timeout(soon, server.game.crashed()).await;
    assert!(running.is_err(), "runs until it crashes");
    server.game.crash_for_test().await;
    tokio::time::timeout(Duration::from_secs(5), server.game.crashed())
        .await
        .expect("noticed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn healthz_fails_when_the_game_loop_stalls() {
    let server = start(config(2)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (status, body) = http_get(server.addr, "/healthz").await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        r#"{"ok":true,"players":0,"max_players":100,"version":"dev"}"#
    );

    server
        .game
        .stall_for_test(Duration::from_millis(2000))
        .await;
    tokio::time::sleep(Duration::from_millis(1400)).await;
    let (status, body) = http_get(server.addr, "/healthz").await;
    assert_eq!(status, 503);
    assert!(body.contains(r#""ok":false"#));

    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(http_get(server.addr, "/healthz").await.0, 200);
}

/// Client files must be revalidated on every use, or a browser can pair a
/// new page with a cached old WASM build after a deploy.
#[tokio::test]
async fn client_files_are_revalidated() {
    let dir = std::env::temp_dir().join(format!("gallop-client-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!DOCTYPE html>").unwrap();
    let mut cfg = config(2);
    cfg.client_dir = dir.clone();
    let server = start(cfg).await;
    let mut tcp = TcpStream::connect(server.addr).await.unwrap();
    tcp.write_all(b"GET /index.html HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    tcp.read_to_string(&mut response).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(
        response
            .lines()
            .any(|l| l.eq_ignore_ascii_case("cache-control: no-cache")),
        "{response}"
    );
}

/// The service worker (M12) comes from the server with its version and file
/// list in front, and is revalidated on every visit so a deploy is seen.
#[tokio::test]
async fn the_service_worker_is_generated_and_revalidated() {
    let dir = std::env::temp_dir().join(format!("gallop-sw-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!DOCTYPE html>").unwrap();
    std::fs::write(dir.join("sw.js"), "// worker").unwrap();
    let mut cfg = config(2);
    cfg.client_dir = dir.clone();
    let server = start(cfg).await;
    let mut tcp = TcpStream::connect(server.addr).await.unwrap();
    tcp.write_all(b"GET /sw.js HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    tcp.read_to_string(&mut response).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let has = |line: &str| response.lines().any(|l| l.eq_ignore_ascii_case(line));
    assert!(has("cache-control: no-cache"), "{response}");
    assert!(
        has("content-type: text/javascript; charset=utf-8"),
        "{response}"
    );
    assert!(response.contains("const VERSION = \""), "{response}");
    assert!(
        response.contains(r#"const FILES = {"index.html":""#),
        "{response}"
    );
    assert!(response.ends_with("// worker"), "{response}");
}

#[tokio::test]
async fn ping_is_answered() {
    let url = start_server(0).await;
    let (mut ws, _) = join(&url).await;
    send(
        &mut ws,
        &ClientMsg::Ping {
            seq: 7,
            client_time_ms: 12.5,
        },
    )
    .await;
    loop {
        if let ServerMsg::Pong {
            seq,
            client_time_ms,
        } = recv(&mut ws).await
        {
            assert_eq!((seq, client_time_ms), (7, 12.5));
            break;
        }
    }
}

#[tokio::test]
async fn server_checks_display_names() {
    let url = start_server(0).await;
    for (typed, kept) in [
        ("  Ada   Lark ", Some("Ada Lark")),
        ("Admin", None),
        ("x", None),
    ] {
        let (mut ws, _) = connect_async(&url).await.unwrap();
        let msg = ClientMsg::Hello {
            protocol: PROTOCOL_VERSION,
            session_token: None,
            name: Some(typed.into()),
            mode: Mode::Endless,
        };
        send(&mut ws, &msg).await;
        match recv(&mut ws).await {
            ServerMsg::Welcome(w) => assert_eq!(w.name.as_deref(), kept, "{typed:?}"),
            other => panic!("expected Welcome, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn spectators_watch_without_a_rider() {
    let server = start(config(3)).await;
    let (mut ws, _) = connect_async(&server.url).await.unwrap();
    let msg = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: None,
        name: None,
        mode: Mode::Watch,
    };
    send(&mut ws, &msg).await;
    let welcome = match recv(&mut ws).await {
        ServerMsg::Welcome(w) => w,
        other => panic!("expected Welcome, got {other:?}"),
    };
    assert!(welcome.spectator);
    let first = next_snapshot(&mut ws).await;
    assert_ne!(first.you.id, 0, "follows a bot");
    assert_eq!(first.players, 0, "a spectator is not a player");
    // Inputs from a spectator are ignored; picking another rider works.
    send(
        &mut ws,
        &ClientMsg::Input {
            seq: 1,
            input: Input::default(),
            target: 0,
        },
    )
    .await;
    send(
        &mut ws,
        &ClientMsg::Watch {
            pick: protocol::WatchPick::Next,
        },
    )
    .await;
    let mut switched = false;
    for _ in 0..10 {
        if next_snapshot(&mut ws).await.you.id != first.you.id {
            switched = true;
            break;
        }
    }
    assert!(switched, "Watch Next moved to another rider");
}

/// `/riders` lists everyone in the game for the watch search, refreshed
/// once a second, never cached.
#[tokio::test]
async fn riders_lists_players_by_name_and_bots() {
    let server = start(config(3)).await;
    let (mut ws, _) = connect_async(&server.url).await.unwrap();
    let msg = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: None,
        name: Some("Ada".into()),
        mode: Mode::Endless,
    };
    send(&mut ws, &msg).await;
    let ada = match recv(&mut ws).await {
        ServerMsg::Welcome(w) => w.rider_id,
        other => panic!("expected Welcome, got {other:?}"),
    };
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let (status, _, body) = http(server.addr, "GET", "/riders", None, None).await;
    assert_eq!(status, 200);
    assert!(
        body.contains(&format!(r#"{{"id":{ada},"name":"Ada","bot":false}}"#)),
        "{body}"
    );
    assert!(
        body.contains(r#""name":null,"bot":true}"#),
        "bots too: {body}"
    );
}

/// Signs in through the HTTP API with the code from the inbox; returns the
/// session token.
async fn sign_in(server: &Server, email: &str) -> String {
    let body = format!(r#"{{"email":"{email}"}}"#);
    let (status, _, _) = http(server.addr, "POST", "/auth/start", Some(&body), None).await;
    assert_eq!(status, 200);
    let mail = server.inbox.lock().unwrap().last().cloned().unwrap();
    assert_eq!(mail.to, email.to_lowercase());
    let code: String = mail.subject.chars().take(6).collect();
    assert!(mail.body.contains(&code));
    let body = format!(r#"{{"email":"{email}","code":"{code}"}}"#);
    let (status, cookie, json) = http(server.addr, "POST", "/auth/verify", Some(&body), None).await;
    assert_eq!(status, 200, "{json}");
    assert!(json.contains(r#""signed_in":true"#));
    cookie.expect("session cookie")
}

async fn hello_name(url: &str, cookie: Option<&str>, name: &str) -> Option<String> {
    let mut request = url.into_client_request().unwrap();
    if let Some(token) = cookie {
        let value = format!("gallop_account={token}").parse().unwrap();
        request.headers_mut().insert("cookie", value);
    }
    let (mut ws, _) = connect_async(request).await.unwrap();
    let msg = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: None,
        name: Some(name.into()),
        mode: Mode::Endless,
    };
    send(&mut ws, &msg).await;
    match recv(&mut ws).await {
        ServerMsg::Welcome(w) => w.name,
        other => panic!("expected Welcome, got {other:?}"),
    }
}

/// Joins as a player sending the session cookie (signed in).
async fn join_signed_in(url: &str, cookie: &str) -> (Ws, Welcome) {
    let mut request = url.into_client_request().unwrap();
    let value = format!("gallop_account={cookie}").parse().unwrap();
    request.headers_mut().insert("cookie", value);
    let (mut ws, _) = connect_async(request).await.unwrap();
    let msg = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: None,
        name: None,
        mode: Mode::Endless,
    };
    send(&mut ws, &msg).await;
    match recv(&mut ws).await {
        ServerMsg::Welcome(w) => (ws, w),
        other => panic!("expected Welcome, got {other:?}"),
    }
}

#[tokio::test]
async fn a_signed_in_players_progress_comes_back_next_time() {
    let server = start(Config {
        reconnect_grace_s: 0.2,
        ..config(0)
    })
    .await;
    let cookie = sign_in(&server, "rider@example.org").await;
    let (mut ws, _) = join_signed_in(&server.url, &cookie).await;
    // Ride (no input: full speed ahead) for a second.
    let mut ridden = 0.0;
    for _ in 0..20 {
        ridden = next_snapshot(&mut ws).await.you.odometer;
    }
    assert!(ridden > 5.0, "{ridden}");
    drop(ws);
    // Past the reconnect grace the rider is removed and its progress saved.
    let mut back = 0.0;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (mut ws, _) = join_signed_in(&server.url, &cookie).await;
        back = next_snapshot(&mut ws).await.you.odometer;
        if back >= ridden {
            break;
        }
    }
    assert!(back >= ridden, "came back with {back} m, had {ridden} m");
}

/// The profile page (`/auth/me`) and the About page (`/totals`) show what
/// the database has, also right after a ride, within the reconnect grace.
#[tokio::test]
async fn profile_and_totals_show_the_saved_progress() {
    let server = start(config(0)).await;
    let cookie = sign_in(&server, "rider@example.org").await;
    let (mut ws, _) = join_signed_in(&server.url, &cookie).await;
    let mut ridden = 0.0;
    for _ in 0..20 {
        ridden = next_snapshot(&mut ws).await.you.odometer;
    }
    drop(ws);
    let field = |body: &str, name: &str| {
        let json: serde_json::Value = serde_json::from_str(body).unwrap();
        json[name].as_f64().unwrap_or(-1.0)
    };
    let mut me = String::new();
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        (_, _, me) = http(server.addr, "GET", "/auth/me", None, Some(&cookie)).await;
        if field(&me, "progress_m") >= ridden {
            break;
        }
    }
    assert!(field(&me, "progress_m") >= ridden, "{me}, rode {ridden} m");
    assert!(field(&me, "created_at") > 1_700_000_000.0, "{me}");
    assert_eq!(
        (field(&me, "unseats"), field(&me, "falls")),
        (0.0, 0.0),
        "{me}"
    );
    let (status, _, totals) = http(server.addr, "GET", "/totals", None, None).await;
    assert_eq!(status, 200);
    assert_eq!(field(&totals, "riders"), 1.0, "{totals}");
    assert!(field(&totals, "progress_m") >= ridden, "{totals}");
    // Guests have neither.
    let (_, _, guest) = http(server.addr, "GET", "/auth/me", None, None).await;
    assert_eq!(field(&guest, "progress_m"), -1.0, "{guest}");
}

/// `/leaderboard` is open to all; signed in, it has your own row, and
/// `/auth/me` your places.
#[tokio::test]
async fn the_leaderboard_lists_signed_in_riders_by_name() {
    let server = start(config(0)).await;
    let get = async |path: &str, cookie: Option<&str>| {
        let (status, _, body) = http(server.addr, "GET", path, None, cookie).await;
        let json: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        (status, json)
    };
    let (status, empty) = get("/leaderboard", None).await;
    assert_eq!(status, 200);
    assert_eq!(empty["rows"], serde_json::json!([]));

    let cookie = sign_in(&server, "rider@example.org").await;
    let name = Some(r#"{"name":"Ada"}"#);
    let (status, _, _) = http(server.addr, "POST", "/account/name", name, Some(&cookie)).await;
    assert_eq!(status, 200);
    let (mut ws, _) = join_signed_in(&server.url, &cookie).await;
    for _ in 0..20 {
        next_snapshot(&mut ws).await;
    }
    server.game.save_progress_now().await;

    let (_, board) = get("/leaderboard?by=km&page=1", Some(&cookie)).await;
    assert_eq!(board["rows"][0]["name"], "Ada", "{board}");
    assert_eq!(board["you"]["rank"], 1, "{board}");
    let (_, guest) = get("/leaderboard?by=km", None).await;
    assert_eq!(guest["rows"], board["rows"]);
    assert!(guest["you"].is_null());
    for period in ["week", "month", "all"] {
        let path = format!("/leaderboard?by=km&period={period}");
        let (_, board) = get(&path, Some(&cookie)).await;
        assert_eq!(board["you"]["rank"], 1, "{period}: {board}");
    }
    // Never fallen: not on that one.
    let (_, falls) = get("/leaderboard?by=falls", Some(&cookie)).await;
    assert_eq!(falls["rows"], serde_json::json!([]));
    let (_, me) = get("/auth/me", Some(&cookie)).await;
    assert_eq!(me["places"]["km"], 1, "{me}");
    assert!(me["places"]["falls"].is_null(), "{me}");
    for bad in ["by=email_hash", "period=year", "page=-1", "page=x"] {
        let (status, _) = get(&format!("/leaderboard?{bad}"), None).await;
        assert_eq!(status, 400, "{bad}");
    }
}

#[tokio::test]
async fn shutting_down_saves_progress_ridden_since_the_last_save() {
    let server = start(config(0)).await;
    let cookie = sign_in(&server, "rider@example.org").await;
    let (mut ws, _) = join_signed_in(&server.url, &cookie).await;
    let mut ridden = 0.0;
    for _ in 0..20 {
        ridden = next_snapshot(&mut ws).await.you.odometer;
    }
    // Still riding, well before the first periodic save (30 s).
    let saved = |server: &Server| {
        let auth = server.auth.clone();
        let cookie = cookie.clone();
        async move {
            auth.rider(Some(cookie), None)
                .await
                .unwrap()
                .account
                .unwrap()
                .progress_m
        }
    };
    assert_eq!(saved(&server).await, 0.0);
    server.game.save_progress_now().await;
    assert!(saved(&server).await >= ridden, "saved less than {ridden} m");
}

/// The game goes on without its database, and what was ridden meanwhile is
/// saved once it is back.
#[tokio::test]
async fn riding_goes_on_while_the_database_is_away() {
    let db = TestDb::new().await;
    let server = start_on(&db, config(0)).await;
    let cookie = sign_in(&server, "rider@example.org").await;
    let name = Some(r#"{"name":"Ada"}"#);
    let (status, _, _) = http(server.addr, "POST", "/account/name", name, Some(&cookie)).await;
    assert_eq!(status, 200);
    let (mut ws, _) = join_signed_in(&server.url, &cookie).await;

    db.stop().await;
    let mut ridden = 0.0;
    for _ in 0..20 {
        ridden = next_snapshot(&mut ws).await.you.odometer;
    }
    assert!(ridden > 0.0);
    server.game.save_progress_now().await; // can't
    // Nobody signed in turns into a guest: an error, not "signed out", and
    // no ride whose progress would be lost.
    let (status, _, _) = http(server.addr, "GET", "/auth/me", None, Some(&cookie)).await;
    assert_eq!(status, 500);
    assert!(server.auth.rider(Some(cookie.clone()), None).await.is_err());
    // Guests ride, but not under a name that might be locked.
    let guest = server.auth.rider(None, Some("Ada".into())).await.unwrap();
    assert_eq!(guest.name, None);
    let (_, welcome) = handshake(&server.url, None).await;
    assert!(matches!(welcome, ServerMsg::Welcome(_)), "{welcome:?}");

    db.start().await;
    // Known before it is saved, and the same after.
    for _ in 0..2 {
        let me = server.auth.rider(Some(cookie.clone()), None).await.unwrap();
        assert_eq!(me.name.as_deref(), Some("Ada"));
        assert!(me.account.unwrap().progress_m >= ridden);
        server.auth.store_saves().await;
    }
}

#[tokio::test]
async fn email_sign_in_locks_a_name() {
    let server = start(config(0)).await;
    let addr = server.addr;
    let (status, _, me) = http(addr, "GET", "/auth/me", None, None).await;
    assert_eq!(status, 200);
    assert!(me.contains(r#""enabled":true"#) && me.contains(r#""signed_in":false"#));

    let ada = sign_in(&server, "Ada@Example.org").await;
    let (_, _, me) = http(addr, "GET", "/auth/me", None, Some(&ada)).await;
    assert!(me.contains(r#""signed_in":true"#) && me.contains(r#""name":null"#));

    // Lock a name; someone else can't take it, even spelled differently.
    let lock = Some(r#"{"name":"Swift Rider"}"#);
    let (status, _, _) = http(addr, "POST", "/account/name", lock, Some(&ada)).await;
    assert_eq!(status, 200);
    let bob = sign_in(&server, "bob@example.org").await;
    let taken = Some(r#"{"name":"swift-rider"}"#);
    let (status, _, _) = http(addr, "POST", "/account/name", taken, Some(&bob)).await;
    assert_eq!(status, 409);
    let (status, _, _) = http(addr, "POST", "/account/name", lock, None).await;
    assert_eq!(status, 401, "guests can't lock names");
    let (_, _, check) = http(addr, "GET", "/names/check?name=SWIFT%20RIDER", None, None).await;
    assert!(check.contains(r#""locked":true"#), "{check}");
    let (_, _, check) = http(
        addr,
        "GET",
        "/names/check?name=Swift%20Rider",
        None,
        Some(&ada),
    )
    .await;
    assert!(check.contains(r#""locked":false"#), "your own name is fine");

    // In the game: a guest asking for it gets a made-up name; Ada always
    // rides under hers, whatever she types.
    assert_eq!(hello_name(&server.url, None, "Swift Rider").await, None);
    assert_eq!(
        hello_name(&server.url, None, "Free Name").await.as_deref(),
        Some("Free Name")
    );
    assert_eq!(
        hello_name(&server.url, Some(&ada), "Anything")
            .await
            .as_deref(),
        Some("Swift Rider")
    );

    // Signing out ends the session; deleting frees the name.
    let (_, cleared, _) = http(addr, "POST", "/auth/logout", None, Some(&bob)).await;
    assert_eq!(cleared.as_deref(), Some(""));
    let (_, _, me) = http(addr, "GET", "/auth/me", None, Some(&bob)).await;
    assert!(me.contains(r#""signed_in":false"#));
    let (status, _, _) = http(addr, "DELETE", "/account", None, Some(&ada)).await;
    assert_eq!(status, 200);
    assert_eq!(
        hello_name(&server.url, None, "Swift Rider")
            .await
            .as_deref(),
        Some("Swift Rider")
    );
}

/// The featured race's seats (M30): no consent to be shown on airace.fun, no
/// seat; asked once; a reminder only to the address the account signs in with.
#[tokio::test]
async fn a_seat_needs_consent_once_and_reminders_go_only_to_your_own_address() {
    let server = start(Config::default()).await;
    let ada = sign_in(&server, "ada@example.com").await;
    let cookie = Some(ada.as_str());
    server
        .auth
        .featured
        .plan(gallop_server::featured::now())
        .await
        .unwrap();
    let (status, _, body) = http(server.addr, "GET", "/featured", None, cookie).await;
    assert_eq!(status, 200);
    let schedule: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(schedule["agreed"], false);
    let race = schedule["races"][2]["id"].as_i64().unwrap();
    let seat = |extra: &str| format!(r#"{{"race":{race}{extra}}}"#);

    let (status, _, body) = http(
        server.addr,
        "POST",
        "/featured/seat",
        Some(&seat("")),
        cookie,
    )
    .await;
    assert_eq!(
        (status, body.contains("needs_consent")),
        (400, true),
        "{body}"
    );
    let (status, _, body) = http(server.addr, "GET", "/featured", None, cookie).await;
    assert!(
        status == 200 && body.contains(r#""seat":null"#),
        "no seat: {body}"
    );

    // Agreeing, with a reminder to someone else's address: no seat yet.
    let other = seat(r#","agree":true,"remind":"bo@example.com""#);
    let (status, _, body) = http(server.addr, "POST", "/featured/seat", Some(&other), cookie).await;
    assert_eq!(
        (status, body.contains("not_your_email")),
        (400, true),
        "{body}"
    );
    // Agreed once: not asked again.
    let mine = seat(r#","remind":"Ada@Example.com""#);
    let (status, _, body) = http(server.addr, "POST", "/featured/seat", Some(&mine), cookie).await;
    assert_eq!(status, 200, "{body}");
    let (_, _, body) = http(server.addr, "GET", "/featured", None, cookie).await;
    let schedule: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (schedule["agreed"].clone(), schedule["seat"].as_i64()),
        (true.into(), Some(race))
    );
    // Without signing in: no seat at all.
    let (status, _, _) = http(server.addr, "POST", "/featured/seat", Some(&seat("")), None).await;
    assert_eq!(status, 401);
}

/// Bets over HTTP (M30 D): the odds for anyone, a quote, a bet only signed
/// in and at the coefficient shown or better, the wallet and the bet listed.
#[tokio::test]
async fn a_bet_over_http_at_the_coefficient_shown() {
    let server = start(Config::default()).await;
    let ada = sign_in(&server, "ada@example.com").await;
    let cookie = Some(ada.as_str());
    let featured = &server.auth.featured;
    featured.plan(gallop_server::featured::now()).await.unwrap();
    let (_, _, body) = http(server.addr, "GET", "/featured", None, None).await;
    let schedule: serde_json::Value = serde_json::from_str(&body).unwrap();
    let race = schedule["races"][1]["id"].as_i64().unwrap();

    let path = format!("/bets/odds?race={race}");
    let (status, _, body) = http(server.addr, "GET", &path, None, None).await;
    assert_eq!(status, 200, "{body}");
    let odds: serde_json::Value = serde_json::from_str(&body).unwrap();
    let key = odds["runners"][4]["key"].as_str().unwrap().to_string();
    assert_eq!(
        (odds["open"].clone(), odds["own"].clone()),
        (true.into(), serde_json::Value::Null)
    );
    let win = odds["runners"][4]["win"].as_f64().unwrap();

    let quote = format!(r#"{{"race":{race},"kind":"win","picks":["{key}"]}}"#);
    let (status, _, body) = http(server.addr, "POST", "/bets/quote", Some(&quote), None).await;
    assert_eq!((status, body), (200, format!(r#"{{"coefficient":{win}}}"#)));

    let bet = |stake, coef: f64| {
        format!(
            r#"{{"race":{race},"kind":"win","picks":["{key}"],"stake":{stake},"coefficient":{coef}}}"#
        )
    };
    let (status, _, _) = http(server.addr, "POST", "/bets", Some(&bet(10, win)), None).await;
    assert_eq!(status, 401, "signed in only");
    let (status, _, body) = http(server.addr, "POST", "/bets", Some(&bet(1001, win)), cookie).await;
    assert_eq!((status, body.contains("no_coins")), (409, true), "{body}");
    let (status, _, body) = http(server.addr, "POST", "/bets", Some(&bet(100, win)), cookie).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(r#""coins":900"#), "{body}");
    // The shown coefficient is now longer than the house offers.
    let (status, _, body) = http(server.addr, "POST", "/bets", Some(&bet(100, win)), cookie).await;
    assert_eq!(
        (status, body.contains("odds_changed")),
        (409, true),
        "{body}"
    );
    let bad = format!(r#"{{"race":{race},"kind":"place","picks":["{key}"],"stake":5}}"#);
    let (status, _, body) = http(server.addr, "POST", "/bets", Some(&bad), cookie).await;
    assert_eq!((status, body.contains("bad_bet")), (400, true), "{body}");

    let (status, _, body) = http(server.addr, "GET", "/bets", None, cookie).await;
    assert_eq!(status, 200);
    let mine: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(mine["coins"], 900);
    assert_eq!(
        (
            mine["open"][0]["stake"].clone(),
            mine["open"][0]["coefficient"].as_f64()
        ),
        (100.into(), Some(win))
    );
    assert!(!body.contains("account"), "no account ids");
}

#[tokio::test]
async fn one_account_on_both_sites_handed_over_once_and_each_site_mails_from_its_own() {
    // The defaults: the game on localhost, airace.fun on airace.localhost.
    let server = start(Config::default()).await;
    let (game, airace) = ("localhost:8080", "airace.localhost:8080");
    let ada = sign_in(&server, "ada@example.com").await;
    let last_mail = || server.inbox.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last_mail().from, "Globe Gallop <no-reply@localhost>");
    let body = Some(r#"{"email":"bo@example.com"}"#);
    let (status, _, _) = http_at(server.addr, airace, "POST", "/auth/start", body, None).await;
    assert_eq!(status, 200);
    let mail = last_mail();
    assert_eq!(mail.from, r#""airace.fun" <no-reply@airace.localhost>"#);
    assert!(
        mail.subject.ends_with("is your airace.fun code"),
        "{}",
        mail.subject
    );
    assert!(mail.body.contains("The same account works on localhost."));

    let me = |host, cookie| http_at(server.addr, host, "GET", "/auth/me", None, cookie);
    let (_, _, body) = me(game, Some(ada.as_str())).await;
    assert!(
        body.contains(r#""other_site":"http://airace.localhost:8080""#),
        "{body}"
    );

    // Signed in on the game: a link to airace.fun.
    let start = |cookie| {
        http_at(
            server.addr,
            game,
            "POST",
            "/auth/handoff/start",
            None,
            cookie,
        )
    };
    assert_eq!(start(None).await.0, 401);
    let (status, _, body) = start(Some(ada.as_str())).await;
    assert_eq!(status, 200, "{body}");
    let url: serde_json::Value = serde_json::from_str(&body).unwrap();
    let url = url["url"].as_str().unwrap();
    let token = url
        .strip_prefix("http://airace.localhost:8080/handoff/#token=")
        .expect(url);
    let take = |host| {
        let body = format!(r#"{{"token":"{token}"}}"#);
        async move {
            http_at(
                server.addr,
                host,
                "POST",
                "/auth/handoff",
                Some(&body),
                None,
            )
            .await
        }
    };
    let (status, cookie, body) = take(airace).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(r#""signed_in":true"#));
    let there = cookie.expect("a session cookie on airace.fun");
    assert_ne!(there, ada);
    let (_, _, body) = me(airace, Some(there.as_str())).await;
    assert!(
        body.contains(r#""signed_in":true"#)
            && body.contains(r#""other_site":"http://localhost:8080""#)
    );
    let (status, cookie, body) = take(airace).await;
    assert_eq!((status, cookie), (400, None), "once: {body}");
    assert!(body.contains("handoff_expired"));
}

#[tokio::test]
async fn sign_in_rejects_bad_codes_and_addresses() {
    let server = start(config(0)).await;
    let addr = server.addr;
    let (status, _, json) = http(
        addr,
        "POST",
        "/auth/start",
        Some(r#"{"email":"nope"}"#),
        None,
    )
    .await;
    assert_eq!((status, json.contains("bad_email")), (400, true));
    let email = Some(r#"{"email":"ada@example.org"}"#);
    let (status, _, _) = http(addr, "POST", "/auth/start", email, None).await;
    assert_eq!(status, 200);
    // The same inbox under other names gets nothing more.
    for (same, refused) in [("x<ada@example.org>", 400), ("ada+x@example.org", 429)] {
        let body = format!(r#"{{"email":"{same}"}}"#);
        let (status, _, _) = http(addr, "POST", "/auth/start", Some(&body), None).await;
        assert_eq!(status, refused, "{same}");
    }
    assert_eq!(server.inbox.lock().unwrap().len(), 1);
    let (status, _, json) = http(addr, "POST", "/auth/start", email, None).await;
    assert_eq!(
        (status, json.contains("retry_after")),
        (429, true),
        "one code a minute"
    );
    let code: String = server.inbox.lock().unwrap()[0]
        .subject
        .chars()
        .take(6)
        .collect();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let body = format!(r#"{{"email":"ada@example.org","code":"{wrong}"}}"#);
    let (status, cookie, json) = http(addr, "POST", "/auth/verify", Some(&body), None).await;
    assert_eq!(status, 400);
    assert!(json.contains(r#""attempts_left":4"#), "{json}");
    assert!(cookie.is_none());
}

#[tokio::test]
async fn settings_are_kept_on_the_account() {
    let server = start(config(0)).await;
    let addr = server.addr;
    let keys = Some(r#"{"settings":{"keys":{"kick":["KeyL"]}}}"#);
    let (status, _, _) = http(addr, "PUT", "/account/settings", keys, None).await;
    assert_eq!(status, 401, "signed out");
    let ada = sign_in(&server, "ada@example.org").await;
    let (status, _, _) = http(addr, "PUT", "/account/settings", keys, Some(&ada)).await;
    assert_eq!(status, 200);
    let (_, _, me) = http(addr, "GET", "/auth/me", None, Some(&ada)).await;
    let me: serde_json::Value = serde_json::from_str(&me).unwrap();
    assert_eq!(me["settings"]["keys"]["kick"][0], "KeyL");
    // Only small JSON objects.
    let list = Some(r#"{"settings":[1,2]}"#);
    let (status, _, _) = http(addr, "PUT", "/account/settings", list, Some(&ada)).await;
    assert_eq!(status, 400);
    let big = format!(r#"{{"settings":{{"x":"{}"}}}}"#, "a".repeat(3000));
    let (status, _, _) = http(addr, "PUT", "/account/settings", Some(&big), Some(&ada)).await;
    assert_eq!(status, 413);
}

#[tokio::test]
async fn a_full_settings_object_fits_and_comes_back_unchanged() {
    // Everything the client keeps (M13 C): two keys per action, volume,
    // vibration, layout, tips and every tip learned.
    let settings = serde_json::json!({
        "keys": {
            "left": ["ArrowLeft", "KeyA"], "right": ["ArrowRight", "KeyD"],
            "brake": ["ArrowDown", "KeyS"], "kick": ["KeyK", "NumpadEnter"],
            "jump": ["KeyJ", "Space"], "magic": ["KeyM", "ShiftRight"], "sound": ["KeyN", "Digit0"]
        },
        "volume": 0.65,
        "vibrate": false,
        "leftHanded": true,
        "tips": false,
        "learned": ["steer", "kick", "jump", "magic", "slipstream", "boost", "cliff", "down", "standings"]
    });
    let body = serde_json::json!({ "settings": settings }).to_string();
    let server = start(config(0)).await;
    let ada = sign_in(&server, "ada@example.org").await;
    let (status, _, _) = http(
        server.addr,
        "PUT",
        "/account/settings",
        Some(&body),
        Some(&ada),
    )
    .await;
    assert_eq!(status, 200);
    let (_, _, me) = http(server.addr, "GET", "/auth/me", None, Some(&ada)).await;
    let me: serde_json::Value = serde_json::from_str(&me).unwrap();
    assert_eq!(me["settings"], settings);
}

/// The response head (status line and headers, lowercased) for a raw GET.
async fn http_head(addr: SocketAddr, path: &str) -> String {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut response = String::new();
    tcp.read_to_string(&mut response).await.unwrap();
    let head = response.split("\r\n\r\n").next().unwrap_or_default();
    head.to_ascii_lowercase()
}

#[tokio::test]
async fn every_response_carries_the_security_headers() {
    let server = start(config(0)).await;
    // The health check, an API reply, and a missing file (the static fallback).
    for path in [
        "/healthz",
        "/auth/me",
        "/names/check?name=Ada",
        "/no-such-file",
    ] {
        let head = http_head(server.addr, path).await;
        for (name, value) in gallop_server::SECURITY_HEADERS {
            let line = format!("{name}: {}", value.to_ascii_lowercase());
            assert!(head.contains(&line), "{path} lacks {name}:\n{head}");
        }
    }
    // In a frame only on our own site (airace.fun's front page, M30 E3).
    assert!(gallop_server::CONTENT_SECURITY_POLICY.contains("frame-ancestors 'self'"));
}

#[tokio::test]
async fn game_connections_from_other_sites_are_refused() {
    let server = start(config(0)).await;
    let with_origin = |origin: &str| {
        let mut req = server.url.as_str().into_client_request().unwrap();
        req.headers_mut().insert("origin", origin.parse().unwrap());
        req
    };
    // Another site's page.
    match connect_async(with_origin("https://evil.example")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(res)) => {
            assert_eq!(res.status(), 403)
        }
        other => panic!("expected 403, got {:?}", other.map(|_| ())),
    }
    // The game's own page (same host and port) gets in.
    let own = format!("http://{}", server.addr);
    let (mut ws, _) = connect_async(with_origin(&own)).await.unwrap();
    send(&mut ws, &hello(None)).await;
    assert!(matches!(recv(&mut ws).await, ServerMsg::Welcome(_)));
}

#[tokio::test]
async fn a_ping_flood_is_cut_to_five_a_second() {
    let server = start(config(0)).await;
    let (mut ws, _) = join(&server.url).await;
    for seq in 0..200 {
        let ping = ClientMsg::Ping {
            seq,
            client_time_ms: 0.0,
        };
        send(&mut ws, &ping).await;
    }
    // Count the pongs for a second (snapshots keep coming meanwhile).
    let mut pongs = 0;
    let until = tokio::time::Instant::now() + Duration::from_secs(1);
    while tokio::time::Instant::now() < until {
        if let ServerMsg::Pong { .. } = recv(&mut ws).await {
            pongs += 1;
        }
    }
    // A burst of one second's worth (5), plus what refills meanwhile.
    assert!((5..=11).contains(&pongs), "{pongs} pongs");
}

#[tokio::test]
async fn name_checks_are_rate_limited_per_address() {
    let server = start(config(0)).await;
    for _ in 0..60 {
        let (status, _) = http_get(server.addr, "/names/check?name=Ada").await;
        assert_eq!(status, 200);
    }
    let (status, body) = http_get(server.addr, "/names/check?name=Ada").await;
    assert_eq!(status, 429, "{body}");
}

/// Asks for a race room; the server's answer.
async fn ask_room(url: &str, mode: Mode, token: Option<SessionToken>) -> (Ws, ServerMsg) {
    let (mut ws, _) = connect_async(url).await.unwrap();
    let hello = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: token,
        name: None,
        mode,
    };
    send(&mut ws, &hello).await;
    let reply = recv(&mut ws).await;
    (ws, reply)
}

async fn enter_room(url: &str, mode: Mode, token: Option<SessionToken>) -> (Ws, RoomWelcome) {
    match ask_room(url, mode, token).await {
        (ws, ServerMsg::RoomWelcome(w)) => (ws, w),
        (_, other) => panic!("expected RoomWelcome, got {other:?}"),
    }
}

/// The room once it is as `wanted` (what comes from its race meanwhile is
/// skipped).
async fn room_until(ws: &mut Ws, wanted: impl Fn(&RoomView) -> bool) -> RoomView {
    loop {
        match recv(ws).await {
            ServerMsg::Room(room) if wanted(&room) => return room,
            ServerMsg::Room(_) | ServerMsg::RaceStart(_) | ServerMsg::Snapshot(_) => {}
            other => panic!("expected Room, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_race_room_from_create_to_start() {
    let server = start(config(0)).await;
    let url = &server.url;
    let (mut a, wa) = enter_room(url, Mode::CreateRace, None).await;
    let room = room_until(&mut a, |_| true).await;
    assert_eq!(room.creator, wa.member_id);
    let code = room.code;
    // The list for the Race page is refreshed once a second.
    let mut listed = String::new();
    for _ in 0..30 {
        listed = http_get(server.addr, "/races").await.1;
        if listed.contains(&code) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(listed.contains(&code), "{listed}");

    let (mut b, wb) = enter_room(url, Mode::JoinRace(code.to_lowercase()), None).await;
    let room = room_until(&mut a, |r| r.members.len() == 2).await;
    assert!(!room.can_start());
    send(&mut b, &ClientMsg::Room(RoomAction::Ready(true))).await;
    room_until(&mut a, RoomView::can_start).await;

    // b drops, and comes back on "Wait for me".
    drop(b);
    room_until(&mut a, |r| r.members[1].away).await;
    let again = Mode::JoinRace(code.clone());
    let (mut b, back) = enter_room(url, again, Some(wb.session_token)).await;
    assert_eq!(back.member_id, wb.member_id);
    let room = room_until(&mut a, |r| !r.members[1].away).await;
    assert!(!room.can_start());

    send(&mut b, &ClientMsg::Room(RoomAction::Ready(true))).await;
    room_until(&mut a, RoomView::can_start).await;
    send(&mut a, &ClientMsg::Room(RoomAction::Start)).await;
    room_until(&mut b, |r| r.racing.is_some()).await;

    // The creator leaves: b takes over, alone.
    send(&mut a, &ClientMsg::Room(RoomAction::Leave)).await;
    let room = room_until(&mut b, |r| r.members.len() == 1).await;
    assert_eq!(room.creator, wb.member_id);
}

/// Waits for `RaceStart`; the game's own client for that race.
async fn race_start(ws: &mut Ws) -> (RaceStart, NetClient) {
    loop {
        match recv(ws).await {
            ServerMsg::RaceStart(start) => return (*start.clone(), NetClient::race(*start)),
            // The race before may still have something on the way.
            ServerMsg::Room(_) | ServerMsg::Snapshot(_) => {}
            other => panic!("expected RaceStart, got {other:?}"),
        }
    }
}

/// Rides at 20 ticks a second for a while, as the page does.
async fn ride(ws: &mut Ws, client: &mut NetClient, ticks: u32) {
    let mut clock = tokio::time::interval(Duration::from_millis(50));
    let began = clock.tick().await;
    for _ in 0..ticks {
        let now = (clock.tick().await - began).as_secs_f64() * 1000.0;
        send(ws, &client.step(Input::default(), now)).await;
        while let Ok(msg) = tokio::time::timeout(Duration::from_millis(1), recv(ws)).await {
            if let ServerMsg::Snapshot(snap) = msg {
                client.on_snapshot(*snap, now);
            }
        }
    }
}

#[tokio::test]
async fn two_players_race_and_one_drops_and_comes_back() {
    let server = start(config(0)).await;
    let url = &server.url;
    // Somebody on the endless road meanwhile.
    let (mut endless, _) = join(url).await;
    let (mut a, wa) = enter_room(url, Mode::CreateRace, None).await;
    let code = room_until(&mut a, |_| true).await.code;
    let (mut b, wb) = enter_room(url, Mode::JoinRace(code.clone()), None).await;
    send(&mut b, &ClientMsg::Room(RoomAction::Ready(true))).await;
    room_until(&mut a, RoomView::can_start).await;
    send(&mut a, &ClientMsg::Room(RoomAction::Start)).await;

    let (start_a, mut ca) = race_start(&mut a).await;
    let (start_b, mut cb) = race_start(&mut b).await;
    assert_eq!(start_a.rider_id, wa.member_id);
    assert_eq!(start_b.rider_id, wb.member_id);
    assert_eq!(start_a.seed, start_b.seed);
    assert_eq!(start_a.race.lines.len(), 2 + 5, "players and bots");

    // Through the countdown and off.
    tokio::join!(ride(&mut a, &mut ca, 60), ride(&mut b, &mut cb, 60));
    let s = ca.me().s;
    assert!(ca.race_view().unwrap().countdown > 0.0);
    drop(b);
    ride(&mut a, &mut ca, 80).await;
    let view = ca.race_view().unwrap();
    assert!(view.countdown == 0.0 && view.time > 0.5, "{view:?}");
    assert!(ca.me().s > s + 1.0);

    // b comes back in time: the same rider in the same race.
    let again = Mode::JoinRace(code);
    let (mut b, back) = enter_room(url, again, Some(wb.session_token)).await;
    assert_eq!(back.member_id, wb.member_id);
    let (start, mut cb) = race_start(&mut b).await;
    assert_eq!((start.seed, start.rider_id), (start_b.seed, wb.member_id));
    ride(&mut b, &mut cb, 10).await;
    assert_eq!(cb.me().id, wb.member_id);
    assert_eq!(cb.race_view().unwrap().countdown, 0.0);

    // The endless road never heard of them.
    assert_eq!(next_snapshot(&mut endless).await.players, 1);

    // Both go back to the room: ready for the next one.
    for ws in [&mut a, &mut b] {
        send(ws, &ClientMsg::Room(RoomAction::QuitRace)).await;
    }
    room_until(&mut b, |r| r.racing.is_none()).await;
    send(&mut b, &ClientMsg::Room(RoomAction::Ready(true))).await;
    room_until(&mut a, RoomView::can_start).await;
    send(&mut a, &ClientMsg::Room(RoomAction::Start)).await;
    let (next, _) = race_start(&mut b).await;
    assert_ne!(next.seed, start_b.seed, "a new track");
}

#[tokio::test]
async fn a_removed_player_is_told() {
    let url = start_server(0).await;
    let (mut a, _) = enter_room(&url, Mode::CreateRace, None).await;
    let code = room_until(&mut a, |_| true).await.code;
    let (mut b, wb) = enter_room(&url, Mode::JoinRace(code), None).await;
    room_until(&mut b, |_| true).await;
    send(&mut a, &ClientMsg::Room(RoomAction::Remove(wb.member_id))).await;
    assert_eq!(recv(&mut b).await, ServerMsg::NoRoom(NoRoom::Removed));
}

#[tokio::test]
async fn trying_race_codes_is_stopped_after_a_while() {
    let url = start_server(0).await;
    let (_a, _) = enter_room(&url, Mode::CreateRace, None).await;
    for _ in 0..30 {
        let (_, answer) = ask_room(&url, Mode::JoinRace("nope".into()), None).await;
        assert_eq!(answer, ServerMsg::NoRoom(NoRoom::NoSuchRace));
    }
    let (_, answer) = ask_room(&url, Mode::JoinRace("nope".into()), None).await;
    assert_eq!(answer, ServerMsg::NoRoom(NoRoom::TooManyTries));
}

#[tokio::test]
async fn players_in_race_rooms_count_toward_the_limit() {
    let url = start(Config {
        max_players: 2,
        ..config(0)
    })
    .await
    .url;
    let (_rider, _) = join(&url).await;
    let (mut a, _) = enter_room(&url, Mode::CreateRace, None).await;
    room_until(&mut a, |_| true).await;
    assert_eq!(handshake(&url, None).await.1, ServerMsg::ServerFull);
    let (_, answer) = ask_room(&url, Mode::CreateRace, None).await;
    assert_eq!(answer, ServerMsg::ServerFull);
}

/// GET with `Accept-Encoding: gzip`: the answer's head (lowercase) and body.
async fn get_gzip(addr: SocketAddr, path: &str, more: &str) -> (String, Vec<u8>) {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nAccept-Encoding: gzip, br\r\n{more}\r\n"
    );
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    tcp.read_to_end(&mut response).await.unwrap();
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&response[..end]).to_ascii_lowercase();
    (head, response[end + 4..].to_vec())
}

#[tokio::test]
async fn client_files_go_out_compressed() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("gallop-gzip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = "let road = 1;\n".repeat(500);
    std::fs::write(dir.join("a.js"), &text).unwrap();
    std::fs::write(dir.join("a.png"), &text).unwrap();
    let mut cfg = config(0);
    cfg.client_dir = dir.clone();
    let server = start(cfg).await;
    let unzip = |body: &[u8]| {
        let mut out = String::new();
        flate2::read::GzDecoder::new(body)
            .read_to_string(&mut out)
            .unwrap();
        out
    };
    // Twice: compressed now, then from memory.
    for _ in 0..2 {
        let (head, body) = get_gzip(server.addr, "/a.js", "").await;
        assert!(head.contains("content-encoding: gzip"), "{head}");
        assert!(head.contains("vary: accept-encoding"), "{head}");
        assert!(head.contains("cache-control: no-cache"), "{head}");
        assert!(head.contains("content-type: text/javascript"), "{head}");
        assert!(head.contains(&format!("content-length: {}", body.len())));
        assert!(body.len() < text.len() / 10);
        assert_eq!(unzip(&body), text);
    }
    // Edited: the new file, not the one in memory.
    std::fs::write(dir.join("a.js"), "let road = 2;").unwrap();
    let (head, body) = get_gzip(server.addr, "/a.js", "").await;
    assert_eq!(unzip(&body), "let road = 2;");
    // Still the same file: nothing is sent again.
    let date = head.split("last-modified: ").nth(1).unwrap();
    let date = date.lines().next().unwrap().to_ascii_uppercase();
    let since = format!("If-Modified-Since: {}\r\n", http_date(&date));
    let (head, body) = get_gzip(server.addr, "/a.js", &since).await;
    assert!(head.starts_with("http/1.1 304"), "{head}");
    assert!(body.is_empty());
    // Pictures, and browsers that don't ask for it, get the plain file.
    let (head, body) = get_gzip(server.addr, "/a.png", "").await;
    assert!(!head.contains("content-encoding"), "{head}");
    assert_eq!(body, text.as_bytes());
    let (_, body) = http_get(server.addr, "/a.js").await;
    assert_eq!(body, "let road = 2;");
    let (head, _) = get_gzip(server.addr, "/missing.js", "").await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// "THU, 10 DEC 2026 ..." as dates are written: "Thu, 10 Dec 2026 ...".
fn http_date(upper: &str) -> String {
    let word = |w: &str| match w {
        "GMT" => w.to_string(),
        _ => w[..1].to_string() + &w[1..].to_ascii_lowercase(),
    };
    upper.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

// ---- Updates: one server hands over to the next ---------------------------------------

/// A server that hands over through `file`: two of them in turn, on one
/// database, are an update. Races on hold it up a second at most.
fn handing_over(file: &std::path::Path) -> Config {
    Config {
        handover_file: Some(file.to_path_buf()),
        max_update_wait_s: 1,
        ..config(0)
    }
}

fn handover_file(name: &str) -> std::path::PathBuf {
    let name = format!("gallop-test-{}-{name}.json", std::process::id());
    std::env::temp_dir().join(name)
}

/// The last snapshot before the server says `Updating`.
async fn until_updating(ws: &mut Ws) -> Snapshot {
    let mut last = None;
    loop {
        match recv(ws).await {
            ServerMsg::Snapshot(s) => last = Some(*s),
            ServerMsg::Updating => return last.expect("a snapshot before"),
            other => panic!("expected Updating, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn riders_keep_their_place_km_and_streak_through_an_update() {
    let file = handover_file("riders");
    let db = TestDb::new().await;
    let before = start_on(&db, handing_over(&file)).await;
    let (mut ada, wa) = join(&before.url).await;
    let (mut bo, wb) = join(&before.url).await;
    for _ in 0..30 {
        next_snapshot(&mut ada).await;
    }
    before.game.hand_over(true).await;
    let last_a = until_updating(&mut ada).await;
    let last_b = until_updating(&mut bo).await;
    assert!(last_a.you.odometer > 10.0, "rode {}", last_a.you.odometer);
    assert!(last_a.you.streak > 0.0);
    // Somebody coming in now is told too.
    let (_, late) = handshake(&before.url, None).await;
    assert_eq!(late, ServerMsg::Updating);

    let after = start_on(&db, handing_over(&file)).await;
    for (was, last) in [(wa, last_a), (wb, last_b)] {
        let (mut ws, back) = rejoin(&after.url, was.session_token).await;
        assert_eq!(back.rider_id, was.rider_id, "the same rider");
        let now = next_snapshot(&mut ws).await.you;
        let then = last.you;
        assert!(
            now.odometer >= then.odometer,
            "{} < {}",
            now.odometer,
            then.odometer
        );
        assert!(
            now.streak >= then.streak,
            "{} < {}",
            now.streak,
            then.streak
        );
        assert!(
            (now.s - then.s).abs() < 30.0,
            "at {} rather than {}",
            now.s,
            then.s
        );
    }
}

#[tokio::test]
async fn a_race_on_holds_the_update_and_the_room_carries_on() {
    let file = handover_file("race");
    let db = TestDb::new().await;
    let before = start_on(&db, handing_over(&file)).await;
    let (mut a, wa) = enter_room(&before.url, Mode::CreateRace, None).await;
    let code = room_until(&mut a, |_| true).await.code;
    send(&mut a, &ClientMsg::Room(RoomAction::Start)).await;
    room_until(&mut a, |r| r.racing.is_some()).await;

    let began = std::time::Instant::now();
    before.game.hand_over(true).await;
    assert!(
        began.elapsed() >= Duration::from_millis(900),
        "waited for the race"
    );
    let mut warned = false;
    loop {
        match recv(&mut a).await {
            ServerMsg::Room(room) => warned |= room.updating && !room.can_start(),
            ServerMsg::Updating => break,
            ServerMsg::RaceStart(_) | ServerMsg::Snapshot(_) => {}
            other => panic!("expected Updating, got {other:?}"),
        }
    }
    assert!(warned, "the room was told no race starts");

    let after = start_on(&db, handing_over(&file)).await;
    let (mut a, back) = enter_room(&after.url, Mode::JoinRace(code), Some(wa.session_token)).await;
    assert_eq!(back.member_id, wa.member_id);
    let room = room_until(&mut a, |r| !r.members[0].away).await;
    assert_eq!(room.creator, wa.member_id);
    assert!(!room.updating);
    assert!(room.can_start(), "racing again");
}

/// Reads until the server closes the connection; `None` if it is still open
/// after `wait`.
async fn read_until_closed(tcp: &mut TcpStream, wait: Duration) -> Option<Vec<u8>> {
    let mut got = Vec::new();
    tokio::time::timeout(wait, tcp.read_to_end(&mut got))
        .await
        .ok()
        .map(|_| got)
}

#[tokio::test]
async fn a_request_head_that_trickles_in_is_cut_off() {
    let server = start(Config {
        header_timeout_s: 1,
        ..config(0)
    })
    .await;
    // Half a request head, then nothing.
    let mut half = TcpStream::connect(server.addr).await.unwrap();
    half.write_all(b"GET /healthz HTTP/1.1\r\nHost: test\r\n")
        .await
        .unwrap();
    // Nothing at all.
    let mut silent = TcpStream::connect(server.addr).await.unwrap();
    let wait = Duration::from_secs(3);
    let answer = read_until_closed(&mut half, wait).await;
    assert!(
        answer.is_some_and(|a| !a.starts_with(b"HTTP/1.1 200")),
        "the half request was not closed"
    );
    assert!(read_until_closed(&mut silent, wait).await.is_some());
}

#[tokio::test]
async fn a_slow_request_head_inside_the_limit_is_answered() {
    let server = start(Config {
        header_timeout_s: 2,
        ..config(0)
    })
    .await;
    let mut tcp = TcpStream::connect(server.addr).await.unwrap();
    tcp.write_all(b"GET /healthz HTTP/1.1\r\n").await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    tcp.write_all(b"Host: test\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let answer = read_until_closed(&mut tcp, Duration::from_secs(3))
        .await
        .unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 200"));
}

#[tokio::test]
async fn serving_ends_on_shutdown_and_leaves_game_connections_open() {
    let db = TestDb::new().await;
    let cfg = config(0);
    let (mailer, _) = Mailer::memory();
    let auth = Arc::new(Auth::new(db.accounts().await, mailer, stable::repository()));
    let game = gallop_server::spawn_game(GameServer::new(&cfg), &cfg, Some(auth.clone()));
    let app = gallop_server::app(game, auth, &cfg);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(gallop_server::serve::serve(
        listener,
        app,
        Duration::from_secs(10),
        async move {
            stopped.await.ok();
        },
    ));
    // A rider, and a page connection kept alive with nothing more to ask.
    let (mut ws, _) = join(&format!("ws://{addr}/ws")).await;
    let mut idle = TcpStream::connect(addr).await.unwrap();
    idle.write_all(b"GET /healthz HTTP/1.1\r\nHost: test\r\n\r\n")
        .await
        .unwrap();
    let mut first = [0u8; 12];
    idle.read_exact(&mut first).await.unwrap();
    assert_eq!(&first, b"HTTP/1.1 200");

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(3), serving)
        .await
        .expect("serving did not end")
        .unwrap();
    assert!(TcpStream::connect(addr).await.is_err());
    // The rider still gets snapshots: the game says when it hands over.
    next_snapshot(&mut ws).await;
}

/// The broadcast on airace.fun's front page (`/ws?tv`) is a guest whoever is
/// signed in there, so it never takes a seat in the race.
#[tokio::test]
async fn the_broadcast_is_a_guest_even_signed_in() {
    let server = start(config(0)).await;
    let ada = sign_in(&server, "ada@example.com").await;
    let cookie = Some(ada.as_str());
    let name = Some(r#"{"name":"Ada"}"#);
    let (status, _, body) = http(server.addr, "POST", "/account/name", name, cookie).await;
    assert_eq!(status, 200, "{body}");
    let name = hello_name(&server.url, cookie, "Zed").await;
    assert_eq!(name.as_deref(), Some("Ada"));
    let name = hello_name(&format!("{}?tv", server.url), cookie, "Zed").await;
    assert_eq!(name.as_deref(), Some("Zed"));
}
