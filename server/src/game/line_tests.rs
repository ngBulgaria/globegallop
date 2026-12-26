//! Whole rides over made-up lines, the real server and the real client code:
//! what the player sees of their own horse (M38), alone and right behind
//! another one they can't ride through (M42), and that nobody is ever drawn
//! going backwards (M43).

use std::collections::{BTreeMap, VecDeque};

use super::test_util::*;
use gallop_shared::net::NetClient;
use gallop_shared::protocol::{ClientMsg, RiderView};
use gallop_shared::rng::Rng;
use gallop_shared::sim::Event;
use gallop_shared::tuning::{HORSE_LENGTH, HORSE_WIDTH};
use gallop_shared::world::signed_delta;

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
    /// The most the server put the horse back at once, metres.
    back: f64,
    /// Seconds at the tail of the horse ahead.
    behind: f64,
    /// Pictures of others looked at, and pictures of anyone further back than
    /// the frame before (a horse, or a rider in the saddle), respawns and
    /// falls into a river aside.
    others: u32,
    backwards: u32,
    /// Pictures of riders in a river, and those not drawn in it.
    in_river: u32,
    beside_river: u32,
}

/// Another player the first one keeps running into: a little ahead, swinging
/// from side to side and braking now and then, with a perfect line.
struct Leader {
    id: u32,
    seq: u32,
    rng: Rng,
    lane: f32,
    lane_until: u64,
    brake_from: u64,
}

impl Leader {
    fn new(g: &mut GameServer, seed: u64) -> Self {
        Self {
            id: join(g),
            seq: 0,
            rng: Rng::new(seed ^ 0x1EAD),
            lane: 0.0,
            lane_until: 0,
            brake_from: 100,
        }
    }

    /// Before each of the server's ticks. Left behind or lost: 15 m ahead of
    /// rider `me` again.
    fn ride(&mut self, g: &mut GameServer, me: u32) {
        let tick = g.sim.tick;
        let at = |g: &GameServer, id: u32| g.sim.rider(id).unwrap().clone();
        let (r, mine) = (at(g, self.id), at(g, me));
        let ahead = signed_delta(mine.s, r.s);
        if mine.is_mounted() && (!r.is_mounted() || !(-8.0..60.0).contains(&ahead)) {
            let i = g.sim.index_of(self.id).unwrap();
            g.sim.riders[i].respawn(mine.s + 15.0, mine.x);
            g.sim.riders[i].set_pace(mine.speed);
        }
        if tick >= self.lane_until {
            self.lane = self.rng.range(-3.5, 3.5);
            self.lane_until = tick + self.rng.range(20.0, 60.0) as u64;
        }
        if tick >= self.brake_from + 12 {
            self.brake_from = tick + self.rng.range(60.0, 160.0) as u64;
        }
        let brake = tick >= self.brake_from && (tick - self.brake_from).is_multiple_of(3);
        let input = Input {
            steer: keys_toward(self.lane - r.x),
            buttons: if brake { Input::BRAKE } else { 0 },
        };
        self.seq += 1;
        queue(g, self.id, self.seq, input);
    }
}

/// The arrow keys: full steering toward a line this far to the side.
fn keys_toward(off: f32) -> i8 {
    if off.abs() < 0.4 {
        0
    } else {
        127 * off.signum() as i8
    }
}

/// Only the server knows of a slip in the mud and of a respawn: the page hears
/// of it later and is put back, on any line. The picture follows within this
/// time (ms: `EASE_MAX_MS` in net.rs, and the 0.1 s a speed is measured
/// over), which isn't judged.
const SETTLES_MS: f64 = 2100.0;

/// Whom we ride with.
#[derive(Clone, Copy, PartialEq)]
enum With {
    /// Nobody, swinging from side to side.
    Nobody,
    /// Behind another player, most of the time right in their line and now
    /// and then out to pass.
    Leader,
    /// The same as alone, among a dozen bots.
    Bots,
}

/// Rides for `secs` seconds with the keys.
fn ride(line: &Line, seed: u64, secs: f64, with: With, seen: &mut Seen) {
    const FRAME: f64 = 1000.0 / 60.0;
    let mut g = match with {
        With::Bots => company(12, 40),
        _ => game(0),
    };
    let id = join(&mut g);
    let mut leader = (with == With::Leader).then(|| Leader::new(&mut g, seed));
    let mut client = NetClient::new(&g.welcome(id));
    let mut rng = Rng::new(seed);
    let (mut up, mut down) = (Way::new(seed * 2, line), Way::new(seed * 2 + 1, line));
    let (mut to_server, mut to_client) = (VecDeque::new(), VecDeque::new());
    let mut next_tick = rng.range(0.0, 50.0) as f64;
    let (mut now, mut due, mut lane, mut lane_until) = (0.0, 0.0, 0.0, 0.0);
    let mut frames: VecDeque<(f64, f64, f32)> = VecDeque::new(); // when, drawn at, speed
    let mut slow_until = 0.0;
    let mut last_drawn: BTreeMap<u32, RiderView> = BTreeMap::new();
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
            if let Some(leader) = &mut leader {
                leader.ride(&mut g, id);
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
            let events = client.on_snapshot(snap, now);
            if events.contains(&Event::Respawned { rider: id }) {
                last_drawn.remove(&id);
            }
            if events.iter().any(put_back) {
                judged_from = now + SETTLES_MS;
                frames.clear();
            }
            let me = client.me();
            let riding = before.is_mounted() && me.is_mounted() && now > 5000.0;
            seen.nudged += u32::from(riding && (me.x - before.x).abs() > 0.2);
            if riding && now > judged_from {
                seen.back = seen.back.max(before.s - me.s);
            }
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
            let me = client.me();
            let ahead = leader.as_ref().and_then(|l| {
                let view = client.view(now, 0.0);
                view.into_iter().find(|r| r.id == l.id)
            });
            let want = ahead.map_or(lane, |r| {
                let gap = signed_delta(me.s, r.s);
                if gap > 0.0 && gap < HORSE_LENGTH + 0.5 && (r.x - me.x).abs() < HORSE_WIDTH {
                    seen.behind += 0.05;
                }
                // One in three times out beside them.
                if lane > 1.2 { r.x - 1.8 } else { r.x }
            });
            let steer = keys_toward(want - me.x);
            let msg = client.step(Input { steer, buttons: 0 }, now);
            to_server.push_back((up.arrives(now, line), msg));
        }
        let truth = client.view(now, (due / 50.0) as f32);
        let views = client.draw(now, (due / 50.0) as f32);
        let in_river = |v: &RiderView| !v.mounted && client.world.gap_at(v.s, v.x);
        for (_, v) in truth.iter().zip(&views).filter(|(t, _)| in_river(t)) {
            seen.in_river += 1;
            seen.beside_river += u32::from(!in_river(v));
        }
        let drawn = views[0].s;
        seen.others += views.len() as u32 - 1;
        let views: BTreeMap<u32, RiderView> = views.into_iter().map(|v| (v.id, v)).collect();
        for (v, was) in views
            .values()
            .filter_map(|v| Some((v, last_drawn.get(&v.id)?)))
        {
            let respawned = v.mounted && !was.mounted && v.horse_s < was.horse_s - 3.0;
            let back = v.horse_s < was.horse_s || v.mounted && v.s != v.horse_s;
            seen.backwards += u32::from(back && !respawned && !in_river(v));
        }
        last_drawn = views;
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
        ride(&line, seed, 90.0, With::Nobody, &mut seen);
    }
    println!("{seen:?}");
    seen
}

fn rides_behind(line: Line) -> Seen {
    let mut seen = Seen::default();
    for seed in 1..=8 {
        ride(&line, seed, 90.0, With::Leader, &mut seen);
    }
    println!("behind another: {seen:?}");
    seen
}

/// Among bots on a line: nobody is drawn going backwards, ever.
fn nobody_goes_backwards(line: Line) -> Seen {
    let mut seen = Seen::default();
    for seed in 1..=4 {
        ride(&line, seed, 90.0, With::Bots, &mut seen);
    }
    println!("among bots: {seen:?}");
    assert!(seen.others > 100_000, "{seen:?}");
    assert_eq!((seen.backwards, seen.beside_river), (0, 0), "{seen:?}");
    seen
}

/// (Without `steady.rs` other riders in the saddle do 17 times a minute, on a
/// line as good as this.)
#[test]
fn nobody_goes_backwards_on_a_steady_line() {
    let seen = nobody_goes_backwards(Line {
        delay: 15.0,
        jitter: 3.0,
        hiccup_every: 1e9,
        hiccup: 0.0,
        page_stops_every: 1e9,
    });
    assert!(seen.in_river > 0, "somebody fell into one: {seen:?}");
}

/// (Without it 60 times a minute.)
#[test]
fn nobody_goes_backwards_on_a_phone() {
    nobody_goes_backwards(Line {
        delay: 40.0,
        jitter: 35.0,
        hiccup_every: 8_000.0,
        hiccup: 300.0,
        page_stops_every: 1e9,
    });
}

#[test]
fn nobody_goes_backwards_on_a_line_that_keeps_stopping() {
    nobody_goes_backwards(Line {
        delay: 60.0,
        jitter: 60.0,
        hiccup_every: 5_000.0,
        hiccup: 900.0,
        page_stops_every: 20_000.0,
    });
}

/// Behind another horse the picture hardly ever slows down for no reason:
/// over 12 minutes each never, once and 3 times. (With a page that doesn't know
/// it can't ride through, 3 times a minute on the two bad lines.)
#[test]
fn behind_another_horse_on_a_steady_line() {
    let seen = rides_behind(Line {
        delay: 15.0,
        jitter: 3.0,
        hiccup_every: 1e9,
        hiccup: 0.0,
        page_stops_every: 1e9,
    });
    assert!(seen.behind > 60.0, "{seen:?}");
    assert_eq!(seen.slowed, 0);
    assert!(seen.back < 0.2, "{seen:?}");
}

#[test]
fn behind_another_horse_on_a_phone() {
    let seen = rides_behind(Line {
        delay: 40.0,
        jitter: 35.0,
        hiccup_every: 8_000.0,
        hiccup: 300.0,
        page_stops_every: 1e9,
    });
    assert!(seen.behind > 60.0, "{seen:?}");
    assert!((seen.slowed as f64) < 0.35 * seen.minutes, "{seen:?}");
}

#[test]
fn behind_another_horse_far_from_the_server() {
    let seen = rides_behind(Line {
        delay: 100.0,
        jitter: 20.0,
        hiccup_every: 1e9,
        hiccup: 0.0,
        page_stops_every: 1e9,
    });
    assert!(seen.behind > 60.0, "{seen:?}");
    assert!((seen.slowed as f64) < 0.35 * seen.minutes, "{seen:?}");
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
