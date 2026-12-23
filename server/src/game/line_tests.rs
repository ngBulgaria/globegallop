//! Whole rides over made-up lines, the real server and the real client code:
//! what the player sees of their own horse (M38).

use std::collections::VecDeque;

use super::test_util::*;
use gallop_shared::net::NetClient;
use gallop_shared::protocol::ClientMsg;
use gallop_shared::rng::Rng;
use gallop_shared::sim::Event;

/// A line (ms): how long a message takes, how much longer at most, how often
/// it stops and for how long at most; and how often the page itself does.
struct Line {
    delay: f64,
    jitter: f32,
    hiccup_every: f32,
    hiccup: f32,
    page_stops_every: f64,
}

/// One way of it: everything arrives in order, as over TCP.
struct Way {
    rng: Rng,
    arrived: f64,
    stopped_until: f64,
    next_stop: f64,
}

impl Way {
    fn new(seed: u64, line: &Line) -> Self {
        let mut rng = Rng::new(seed);
        let next_stop = rng.range(0.3, 1.7) as f64 * line.hiccup_every as f64;
        Self {
            rng,
            arrived: 0.0,
            stopped_until: 0.0,
            next_stop,
        }
    }

    fn arrives(&mut self, sent: f64, line: &Line) -> f64 {
        if sent >= self.next_stop {
            self.stopped_until = sent + self.rng.range(0.3 * line.hiccup, line.hiccup) as f64;
            self.next_stop = sent + self.rng.range(0.3, 1.7) as f64 * line.hiccup_every as f64;
        }
        let at = sent.max(self.stopped_until) + line.delay;
        self.arrived = self
            .arrived
            .max(at + self.rng.range(0.0, line.jitter) as f64);
        self.arrived
    }
}

#[derive(Debug, Default)]
struct Seen {
    minutes: f64,
    /// Times the picture rode over 12% slower than the horse does, for no
    /// reason in the game (see [`SETTLES_MS`]).
    slowed: u32,
    /// Times the server moved the horse sideways (over 0.2 m).
    nudged: u32,
    /// Ticks without an input in time.
    late: u32,
}

/// Only the server knows of a slip in the mud and of a respawn: the page hears
/// of it later and is put back, on any line. The picture follows within this
/// time (ms: `EASE_MAX_MS` in net.rs, and the 0.1 s a speed is measured
/// over), which isn't judged.
const SETTLES_MS: f64 = 2100.0;

/// Rides alone for `secs` seconds, swinging from side to side with the keys.
fn ride(line: &Line, seed: u64, secs: f64, seen: &mut Seen) {
    const FRAME: f64 = 1000.0 / 60.0;
    let mut g = game(0);
    let id = join(&mut g);
    let mut client = NetClient::new(&g.welcome(id));
    let mut rng = Rng::new(seed);
    let (mut up, mut down) = (Way::new(seed * 2, line), Way::new(seed * 2 + 1, line));
    let (mut to_server, mut to_client) = (VecDeque::new(), VecDeque::new());
    let mut next_tick = rng.range(0.0, 50.0) as f64;
    let (mut now, mut due, mut lane, mut lane_until) = (0.0, 0.0, 0.0, 0.0);
    let mut frames: VecDeque<(f64, f64, f32)> = VecDeque::new(); // when, drawn at, speed
    let mut slow_until = 0.0;
    let mut judged_from = 5000.0;
    let mut page_stops = line.page_stops_every;
    while now < secs * 1000.0 {
        let stop = if now >= page_stops { 400.0 } else { 0.0 };
        if stop > 0.0 {
            page_stops += line.page_stops_every;
            frames.clear(); // nothing is drawn: judged from here on
        }
        now += FRAME + stop;
        while next_tick <= now {
            while to_server.front().is_some_and(|(at, _)| *at <= next_tick) {
                let (_, msg) = to_server.pop_front().unwrap();
                if let ClientMsg::Input { seq, input, target } = msg {
                    g.queue_input(id, seq, input, target);
                }
            }
            let snap = snapshot_for(&tick(&mut g), id).clone();
            seen.late += u32::from(snap.waiting < 0);
            to_client.push_back((down.arrives(next_tick, line), snap));
            next_tick += 50.0;
        }
        while to_client.front().is_some_and(|(at, _)| *at <= now) {
            let (_, snap) = to_client.pop_front().unwrap();
            let before = client.me().clone();
            let put_back = |e: &Event| matches!(e, Event::Slipped { .. } | Event::Respawned { .. });
            if client.on_snapshot(snap, now).iter().any(put_back) {
                judged_from = now + SETTLES_MS;
                frames.clear();
            }
            let me = client.me();
            let riding = before.is_mounted() && me.is_mounted() && now > 5000.0;
            seen.nudged += u32::from(riding && (me.x - before.x).abs() > 0.2);
        }
        if client.take_skipped() {
            due = 0.0;
        } else {
            due += (FRAME + stop).min(250.0) * client.pace();
        }
        while due >= 50.0 {
            due -= 50.0;
            if now > lane_until {
                lane = rng.range(-3.5, 3.5);
                lane_until = now + rng.range(1000.0, 3000.0) as f64;
            }
            let off = lane - client.me().x;
            let steer = if off.abs() < 0.4 {
                0
            } else {
                127 * off.signum() as i8
            };
            let msg = client.step(Input { steer, buttons: 0 }, now);
            to_server.push_back((up.arrives(now, line), msg));
        }
        let drawn = client.view(now, (due / 50.0) as f32)[0].s;
        if !client.me().is_mounted() {
            frames.clear();
            continue;
        }
        frames.push_back((now, drawn, client.me().speed));
        while frames.front().is_some_and(|f| f.0 < now - 101.0) {
            frames.pop_front();
        }
        let first = frames[0];
        if now < judged_from || now - first.0 < 80.0 || client.me().speed < 8.0 {
            continue;
        }
        let shown = (drawn - first.1) / (now - first.0) * 1000.0;
        // The slowest it was: a speed pad's kick is drawn a tick later.
        let own = frames.iter().map(|f| f.2 as f64).fold(f64::MAX, f64::min);
        if shown < own * 0.88 {
            seen.slowed += u32::from(now > slow_until);
            slow_until = now + 250.0;
        }
    }
    seen.minutes += secs / 60.0;
}

fn rides(line: Line) -> Seen {
    let mut seen = Seen::default();
    for seed in 1..=4 {
        ride(&line, seed, 90.0, &mut seen);
    }
    println!("{seen:?}");
    seen
}

#[test]
fn a_steady_line_never_slows_our_horse() {
    let seen = rides(Line {
        delay: 15.0,
        jitter: 3.0,
        hiccup_every: 1e9,
        hiccup: 0.0,
        page_stops_every: 1e9,
    });
    assert_eq!((seen.slowed, seen.nudged), (0, 0));
}

#[test]
fn hiccups_on_wifi_dont_slow_our_horse() {
    let seen = rides(Line {
        delay: 20.0,
        jitter: 15.0,
        hiccup_every: 15_000.0,
        hiccup: 180.0,
        page_stops_every: 1e9,
    });
    assert!(seen.late > 0, "it is shaky");
    assert!((seen.slowed as f64) < 0.5 * seen.minutes, "{seen:?}");
}

#[test]
fn hiccups_on_a_phone_dont_slow_our_horse() {
    // Slowed 8 times a minute before M38.
    let seen = rides(Line {
        delay: 40.0,
        jitter: 35.0,
        hiccup_every: 8_000.0,
        hiccup: 300.0,
        page_stops_every: 1e9,
    });
    assert!((seen.slowed as f64) < 1.0 * seen.minutes, "{seen:?}");
}

#[test]
fn a_page_that_stops_now_and_then_is_soon_in_time_again() {
    let seen = rides(Line {
        delay: 40.0,
        jitter: 10.0,
        hiccup_every: 1e9,
        hiccup: 0.0,
        page_stops_every: 10_000.0,
    });
    // 8 ticks are gone each time; then it takes less than 2 s.
    let stops = seen.minutes * 6.0;
    assert!((seen.late as f64) < 40.0 * stops, "{seen:?}");
}
