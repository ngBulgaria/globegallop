//! Load test: opens N WebSocket clients that play like people would (some
//! braking, steering that keeps them on the road, the odd kick and jump) and reports
//! what they received. Watch the server's summary line for its side.
//!
//!   cargo run --release -p gallop-loadtest -- --clients 100 --secs 60
//!
//! The server's per-IP cap and player limit apply to the load test too, so
//! run the server with e.g. `MAX_CONNECTIONS_PER_IP=0 MAX_PLAYERS=500`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use gallop_shared::protocol::{self, ClientMsg, Mode, PROTOCOL_VERSION, ServerMsg};
use gallop_shared::rider::Input;
use gallop_shared::rng::Rng;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

struct Options {
    url: String,
    clients: usize,
    secs: u64,
    ramp: Duration,
    tick_rate: u32,
}

impl Options {
    fn from_args() -> Result<Self, String> {
        let mut o = Options {
            url: "ws://127.0.0.1:8080/ws".into(),
            clients: 50,
            secs: 30,
            ramp: Duration::from_millis(20),
            tick_rate: 20,
        };
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or(format!("{flag} needs a value"));
            let num = |v: String| v.parse::<u64>().map_err(|_| format!("bad number: {v}"));
            match flag.as_str() {
                "--url" => o.url = value()?,
                "--clients" => o.clients = num(value()?)? as usize,
                "--secs" => o.secs = num(value()?)?,
                "--ramp-ms" => o.ramp = Duration::from_millis(num(value()?)?),
                "--help" | "-h" => {
                    return Err("options: --url URL --clients N --secs S --ramp-ms MS".into());
                }
                _ => return Err(format!("unknown option {flag} (try --help)")),
            }
        }
        Ok(o)
    }
}

#[derive(Default)]
struct Totals {
    joined: AtomicU64,
    full: AtomicU64,
    failed: AtomicU64,
    dropped: AtomicU64,
    snapshots: AtomicU64,
    bytes_in: AtomicU64,
    rtt_us_sum: AtomicU64,
    rtt_count: AtomicU64,
}

#[tokio::main]
async fn main() {
    let o = match Options::from_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    println!(
        "{} clients against {} for {} s (one every {} ms)",
        o.clients,
        o.url,
        o.secs,
        o.ramp.as_millis()
    );
    let totals = Arc::new(Totals::default());
    let start = Instant::now();
    let end = start + Duration::from_secs(o.secs) + o.ramp * o.clients as u32;
    let mut tasks = Vec::new();
    for k in 0..o.clients {
        tasks.push(tokio::spawn(client(
            k as u64,
            o.url.clone(),
            o.tick_rate,
            end,
            totals.clone(),
        )));
        tokio::time::sleep(o.ramp).await;
    }
    println!(
        "all clients started after {:.1} s",
        start.elapsed().as_secs_f64()
    );
    // Measure the steady state only, after the ramp.
    let before = (
        totals.snapshots.load(Relaxed),
        totals.bytes_in.load(Relaxed),
    );
    let rtt_before = (
        totals.rtt_us_sum.load(Relaxed),
        totals.rtt_count.load(Relaxed),
    );
    let steady = Instant::now();
    for t in tasks {
        let _ = t.await;
    }
    let secs = steady.elapsed().as_secs_f64();
    let joined = totals.joined.load(Relaxed);
    let per_client = |n: u64| n as f64 / secs / joined.max(1) as f64;
    let snaps = totals.snapshots.load(Relaxed) - before.0;
    let bytes = totals.bytes_in.load(Relaxed) - before.1;
    let rtt_n = totals.rtt_count.load(Relaxed) - rtt_before.1;
    let rtt_sum = totals.rtt_us_sum.load(Relaxed) - rtt_before.0;
    println!(
        "joined {joined}, full {}, failed {}, dropped early {}",
        totals.full.load(Relaxed),
        totals.failed.load(Relaxed),
        totals.dropped.load(Relaxed)
    );
    println!(
        "per client: {:.1} snapshots/s, {:.1} KB/s in; all clients: {:.0} KB/s in; app RTT avg {:.1} ms",
        per_client(snaps),
        per_client(bytes) / 1000.0,
        bytes as f64 / secs / 1000.0,
        rtt_sum as f64 / rtt_n.max(1) as f64 / 1000.0
    );
}

/// One simulated player until `end`.
async fn client(k: u64, url: String, tick_rate: u32, end: Instant, totals: Arc<Totals>) {
    let Ok((ws, _)) = connect_async(&url).await else {
        totals.failed.fetch_add(1, Relaxed);
        return;
    };
    let (mut tx, mut rx) = ws.split();
    let hello = ClientMsg::Hello {
        protocol: PROTOCOL_VERSION,
        session_token: None,
        name: None,
        mode: Mode::Endless,
    };
    if tx.send(binary(&hello)).await.is_err() {
        totals.failed.fetch_add(1, Relaxed);
        return;
    }
    match next_server_msg(&mut rx).await {
        Some(ServerMsg::Welcome(_)) => {
            totals.joined.fetch_add(1, Relaxed);
        }
        Some(ServerMsg::ServerFull) => {
            totals.full.fetch_add(1, Relaxed);
            return;
        }
        _ => {
            totals.failed.fetch_add(1, Relaxed);
            return;
        }
    }

    // The reader shares our lateral position so steering can keep us on the road.
    let x_bits = Arc::new(AtomicU32::new(0));
    // The last input the server used: after a hiccup ours go on from there.
    let ack = Arc::new(AtomicU32::new(0));
    let reader = {
        let (x_bits, ack, totals) = (x_bits.clone(), ack.clone(), totals.clone());
        let started = Instant::now();
        tokio::spawn(async move {
            while let Some(Ok(msg)) = rx.next().await {
                let Message::Binary(bytes) = msg else {
                    continue;
                };
                totals.bytes_in.fetch_add(bytes.len() as u64, Relaxed);
                match protocol::decode::<ServerMsg>(&bytes) {
                    Ok(ServerMsg::Snapshot(s)) => {
                        totals.snapshots.fetch_add(1, Relaxed);
                        x_bits.store(s.you.x.to_bits(), Relaxed);
                        ack.store(s.ack_seq, Relaxed);
                    }
                    Ok(ServerMsg::Pong { client_time_ms, .. }) => {
                        let now_ms = started.elapsed().as_secs_f64() * 1000.0;
                        let rtt_us = ((now_ms - client_time_ms) * 1000.0).max(0.0);
                        totals.rtt_us_sum.fetch_add(rtt_us as u64, Relaxed);
                        totals.rtt_count.fetch_add(1, Relaxed);
                    }
                    _ => {}
                }
            }
        })
    };

    let mut rng = Rng::new(0x5eed_0000 + k);
    let mut every = tokio::time::interval(Duration::from_secs_f64(1.0 / tick_rate as f64));
    let started = Instant::now();
    let mut wobble = 0.0f32;
    let mut seq = 0u32;
    while Instant::now() < end {
        every.tick().await;
        if reader.is_finished() {
            totals.dropped.fetch_add(1, Relaxed);
            return;
        }
        seq = seq.max(ack.load(Relaxed)) + 1;
        wobble = (wobble + rng.range(-0.15, 0.15)).clamp(-0.6, 0.6);
        let x = f32::from_bits(x_bits.load(Relaxed));
        let input = Input {
            steer: Input::quantize_steer(wobble - x / 4.0),
            buttons: if rng.chance(0.02) {
                Input::KICK
            } else if rng.chance(0.01) {
                Input::JUMP
            } else if rng.chance(0.05) {
                Input::BRAKE
            } else {
                0
            },
        };
        let mut msgs = vec![binary(&ClientMsg::Input {
            seq,
            input,
            target: 0,
        })];
        if seq.is_multiple_of(tick_rate) {
            let client_time_ms = started.elapsed().as_secs_f64() * 1000.0;
            msgs.push(binary(&ClientMsg::Ping {
                seq,
                client_time_ms,
            }));
        }
        for m in msgs {
            if tx.send(m).await.is_err() {
                totals.dropped.fetch_add(1, Relaxed);
                return;
            }
        }
    }
    let _ = tx.close().await;
    reader.abort();
}

fn binary(msg: &ClientMsg) -> Message {
    Message::Binary(protocol::encode(msg).unwrap().into())
}

async fn next_server_msg<S>(rx: &mut S) -> Option<ServerMsg>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let wait = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(msg)) = rx.next().await {
            if let Message::Binary(bytes) = msg {
                return protocol::decode(&bytes).ok();
            }
        }
        None
    });
    wait.await.ok().flatten()
}
