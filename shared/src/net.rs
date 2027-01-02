//! Client-side netcode, kept free of I/O so it is unit-testable:
//!
//! - **Prediction:** the local rider is moved immediately with the player's
//!   input using the same [`Rider::step`] as the server.
//! - **Reconciliation:** each snapshot carries the server's state for the
//!   local rider plus the last input it applied; the client takes that state
//!   and replays the inputs the server has not seen yet.
//! - **Interpolation:** other riders are drawn a little in the past
//!   ([`INTERPOLATION_DELAY_TICKS`], more on a shaky line: [`delay_for`]),
//!   blended between the two snapshots around that time, so they move
//!   smoothly despite network jitter.
//! - **Never backwards (M43):** whatever the three above come to, nobody is
//!   drawn further back than a frame before ([`crate::steady`]).
//! - **Watching:** a spectator has no rider: `me` is whoever the server
//!   says we follow, interpolated like everyone else and drawn first.
//! - **Racing (M19):** the same, on a lap track: nobody moves before GO, in
//!   the prediction too. Once we finished, the server steers our horse, and
//!   when it has left the race we watch the others.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::contact::{Body, Room, room_among};
use crate::magic::{Entity, Orb};
use crate::protocol::RaceStart;
use crate::protocol::{
    ClientMsg, INTEREST_RADIUS, RiderInfo, RiderView, Snapshot, Standings, Welcome,
};
use crate::race::{RaceView, countdown_ticks};
use crate::rider::{Input, Rider, Surroundings};
use crate::sim::{Event, in_kick_reach, kick_aim};
use crate::steady::Steady;
use crate::tuning::{ACCELERATION, BRAKE_DECELERATION, HOLD_LOOK, HORSE_STOP_DECELERATION};
use crate::world::{World, signed_delta};

/// How far in the past other riders are drawn on a steady line, in server
/// ticks (100 ms at 20 Hz)...
pub const INTERPOLATION_DELAY_TICKS: f64 = 2.0;
/// ...and at most, on a shaky one (250 ms at 20 Hz): the further back, the
/// longer a rider who brakes hard is drawn a little wrong (see `moved_on`).
const MAX_DELAY_TICKS: f64 = 5.0;
/// Each ms that snapshots arrive away from when expected (on average) draws
/// others this many ms further back.
const JITTER_DELAY: f64 = 2.0;
/// How much of each snapshot's lateness goes into the average.
const JITTER_RATE: f64 = 0.05;
/// How far behind our clock others are drawn (the server clock's offset
/// plus the delay) changes by at most this much of the time that passes: the
/// drawn time runs at most 10 % faster or slower, so others never jump or go
/// backwards.
const LAG_RATE: f64 = 0.1;
/// Unacknowledged inputs kept for replay (10 s at 20 Hz).
const MAX_PENDING: usize = 200;
/// Snapshots kept for interpolation.
const SNAPSHOT_BUFFER: usize = 20;
/// Others are moved on to our own time by at most this much (seconds), so
/// a stalled connection doesn't fling them ahead.
const MAX_LEAD_S: f64 = 0.5;
/// Moves bigger than this between two states are teleports (respawns): not blended.
pub(crate) const TELEPORT_DISTANCE: f32 = 30.0;
/// Horses near us (M42) are taken to go on slowing down or speeding up and
/// moving sideways as they last did for this long, seconds…
const TREND_S: f32 = 0.2;
/// …sideways at most this fast, m/s (more is a rider moved, not steering).
const TREND_SIDE: f32 = 8.0;
/// Back in the saddle this far (m) from where they were on foot is a respawn,
/// however near: not blended either (on foot nobody gets that far in a tick).
pub(crate) const RESPAWN_DISTANCE: f32 = 3.0;
/// When the server corrects where our rider is (an input came late or not
/// at all), the picture follows within this time (ms) instead of jumping…
const EASE_MS: f64 = 200.0;
/// …or longer when the correction puts us further back: the picture is
/// pulled back at most this share of our speed, so it slows down rather
/// than going backwards (2026-12-21: a big correction drew a frame or two
/// back)…
const EASE_PULL: f64 = 0.5;
/// …but within this time (ms) whatever the speed (standing still, say; was
/// 1000: at a stumble's walk that still pulled the picture back).
const EASE_MAX_MS: f64 = 2000.0;
/// Put further back than this (m) isn't late inputs but another place (the
/// server respawned us where we thought we had remounted): the picture cuts.
const EASE_BACK_MOST_M: f64 = 10.0;
/// Others are drawn at the tick our own rider is at. When this page stood
/// still or an input was let go, that tick moves by one or more at once; the others
/// follow by at most this share of the time that passes, so they ride a bit
/// slower or faster for a moment and never hop (M33 A)…
const HOP_RATE: f64 = 0.4;
/// …unless it is more than this many ticks: then they are drawn there at once.
const HOP_MOST: f64 = 10.0;
/// A correction smaller than this (m) is no new one: what is being eased goes
/// on, it doesn't start over (every snapshot brings one, mostly 0)…
const EASE_NEW_M: f64 = 0.01;
/// …over at least this long (ms).
const EASE_MIN_MS: f64 = 50.0;
/// A snapshot arriving this much later (ms) than the clock expects is a
/// hitch on the way or in this page (building the world, a phone's garbage
/// collection), not a new clock: it makes others drawn further back (more
/// jitter), it doesn't move the clock…
const CLOCK_LATE_MS: f64 = 250.0;
/// …unless they keep coming that late for this long (ms): the line got
/// slower. (Those held up by one hitch all arrive together.)…
const CLOCK_LATE_FOR_MS: f64 = 500.0;
/// …or one is this far off either way (a hidden tab, another server): then
/// the clock starts over. (Was: any snapshot 250 ms off reset the clock at
/// once, and the riders drawn jumped back, then on, 2026-12-21.)
const CLOCK_JUMP_MS: f64 = 2000.0;

/// Our ticks run this much faster while some inputs reach the server too
/// late, and slower while more than one is always waiting there (M38: it no
/// longer throws any away, which drew our horse slower for a moment)…
const PACE_STEP: f64 = 0.04;
/// …judged by this many snapshots (2 s)…
const PACE_SNAPSHOTS: usize = 40;
/// …and never faster while this many are waiting.
const PACE_WAITING_MOST: i8 = 3;
/// Behind the server by this many inputs or more, this page stood still (a
/// freeze, a hidden tab): it goes on from where the server is.
const STOOD_STILL_INPUTS: i32 = 2;

pub struct NetClient {
    pub world: World,
    pub my_id: u32,
    /// Seconds per tick.
    pub dt: f32,
    me: Rider,
    prev_me: Rider,
    /// How far from where our rider is we still drew them at `eased_at`
    /// (client time, ms), along the road and sideways; gone after `ease_ms`.
    ease: (f64, f32),
    eased_at: f64,
    /// How long (ms) what is left at `eased_at` takes to go.
    ease_ms: f64,
    /// When (client time, ms) it must be gone.
    ease_until: f64,
    /// How many ticks from our own the others were still drawn at `hop_at`
    /// (client time, ms), on the way to 0 (see [`HOP_RATE`]).
    hop: f64,
    hop_at: f64,
    has_state: bool,
    around: Surroundings,
    /// The horses around us in the newest snapshot that can be run into (M42).
    near: Vec<Near>,
    gaps: (Option<f32>, Option<f32>),
    next_seq: u32,
    /// Inputs not yet applied by the server, with the kick side we predicted.
    pending: VecDeque<(u32, Input, f32)>,
    /// How many inputs were waiting on the server, by snapshot (see [`PACE_STEP`]).
    waiting: VecDeque<i8>,
    /// How many inputs we are ahead of what the server has used, on average.
    ahead: f64,
    /// We went on from where the server is: the time due isn't to be ridden.
    skipped: bool,
    snapshots: VecDeque<Snapshot>,
    /// Client time (ms) minus server time (ms) as seen in arriving snapshots.
    clock_offset_ms: Option<f64>,
    /// How far (ms) snapshots arrive from when expected, on average.
    jitter_ms: f64,
    /// Since when (client time, ms) every snapshot has come [`CLOCK_LATE_MS`]
    /// late or more.
    late_since: Option<f64>,
    /// Client time minus the server time others are drawn at (ms): `lag_from`
    /// at client time `lag_at`, on its way to `lag_to` (see [`LAG_RATE`]).
    lag_from: f64,
    lag_to: f64,
    lag_at: f64,
    pub players: u16,
    /// Display names of riders seen so far (the server sends each once).
    pub names: BTreeMap<u32, String>,
    /// Riders the server said are bots.
    pub bots: BTreeSet<u32>,
    /// The standings from the newest snapshot.
    pub standings: Standings,
    /// A spectator connection: nothing to predict, `me` is the followed rider.
    pub spectator: bool,
    racing: Option<Racing>,
    /// Where everyone was last drawn (M43).
    steady: Steady,
}

/// The race we are in.
struct Racing {
    /// The last tick before GO.
    go: u64,
    /// The newest table, and the tick it was made.
    view: RaceView,
    at: u64,
}

impl NetClient {
    pub fn new(welcome: &Welcome) -> Self {
        let me = Rider::new(welcome.rider_id, 0.0, 0.0);
        Self {
            world: World::generate(welcome.world_seed as u64),
            my_id: welcome.rider_id,
            dt: 1.0 / welcome.tick_rate.max(1) as f32,
            prev_me: me.clone(),
            me,
            ease: (0.0, 0.0),
            eased_at: 0.0,
            ease_ms: EASE_MS,
            ease_until: 0.0,
            hop: 0.0,
            hop_at: 0.0,
            has_state: false,
            around: Surroundings::default(),
            near: Vec::new(),
            gaps: (None, None),
            next_seq: 1,
            pending: VecDeque::new(),
            waiting: VecDeque::new(),
            ahead: 0.0,
            skipped: false,
            snapshots: VecDeque::new(),
            clock_offset_ms: None,
            jitter_ms: 0.0,
            late_since: None,
            lag_from: 0.0,
            lag_to: 0.0,
            lag_at: 0.0,
            players: 0,
            names: BTreeMap::new(),
            bots: BTreeSet::new(),
            standings: Standings::default(),
            spectator: welcome.spectator,
            racing: None,
            steady: Steady::default(),
        }
    }

    /// Riding in a race or spectating it, from the server's `RaceStart`.
    pub fn race(start: RaceStart) -> Self {
        let mut client = Self::new(&Welcome {
            protocol: crate::protocol::PROTOCOL_VERSION,
            world_id: 0,
            rider_id: start.rider_id,
            session_token: [0; 16],
            world_seed: start.seed,
            tick_rate: start.tick_rate,
            name: None,
            spectator: start.rider_id == 0,
        });
        client.world = World::laps(start.seed as u64, start.race.rules.lap_chunks);
        client.racing = Some(Racing {
            go: countdown_ticks(start.tick_rate) as u64,
            view: start.race,
            at: 0,
        });
        client
    }

    /// The race as of the tick our own rider is at (none: the endless road).
    pub fn race_view(&self) -> Option<RaceView> {
        let race = self.racing.as_ref()?;
        let mut view = race.view.clone();
        if view.over || self.snapshots.is_empty() {
            return Some(view);
        }
        let now = self.my_tick();
        view.countdown = ((race.go as f64 - now) * self.dt as f64).max(0.0) as f32;
        view.time = ((now - race.go as f64) * self.dt as f64).max(0.0) as f32;
        let since = ((now - race.at as f64) * self.dt as f64).max(0.0) as f32;
        view.ends_in = view.ends_in.map(|t| (t - since).max(0.0));
        Some(view)
    }

    /// We crossed the finish line: the server steers.
    fn finished(&self) -> bool {
        let lines = self.racing.iter().flat_map(|r| &r.view.lines);
        lines
            .filter(|l| l.id == self.my_id)
            .any(|l| l.finish.is_some())
    }

    /// Does a rider move in tick `tick` (nobody does before GO)?
    fn runs(&self, tick: u64) -> bool {
        self.racing.as_ref().is_none_or(|r| tick > r.go)
    }

    /// The predicted local rider.
    pub fn me(&self) -> &Rider {
        &self.me
    }

    /// Pull and drafting from the newest snapshot.
    pub fn around(&self) -> Surroundings {
        self.around
    }

    /// Distance to the nearest rider ahead / behind, from the newest snapshot.
    pub fn gaps(&self) -> (Option<f32>, Option<f32>) {
        self.gaps
    }

    /// Orbs within view of the predicted rider, with whether each is there
    /// (from the newest snapshot).
    pub fn orbs(&self) -> Vec<(Orb, bool)> {
        let taken: &[u32] = self.snapshots.back().map_or(&[], |s| &s.orbs_taken);
        self.world
            .orbs_near(self.me.s - INTEREST_RADIUS as f64, 2.0 * INTEREST_RADIUS)
            .into_iter()
            .map(|o| (o, !taken.contains(&o.id)))
            .collect()
    }

    /// Spell objects on the road, from the newest snapshot.
    pub fn entities(&self) -> &[Entity] {
        self.snapshots.back().map_or(&[], |s| &s.entities)
    }

    /// Riders other than me in the newest snapshot.
    pub fn nearby(&self) -> usize {
        // A spectator's snapshots also hold the followed rider (see on_snapshot).
        let n = self.snapshots.back().map_or(0, |s| s.riders.len());
        n.saturating_sub(self.spectator as usize)
    }

    /// One local tick at client time `now_ms`: predicts the local rider
    /// (including starting a kick or jump) and returns the message to send,
    /// with the rider a kick went at on screen (see [`NetClient::predict_kick`]).
    pub fn step(&mut self, mut input: Input, now_ms: f64) -> ClientMsg {
        if self.finished() {
            input = Input::default();
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        let (aim, target) = if input.pressed(Input::KICK) {
            self.predict_kick(input.steer(), now_ms)
        } else {
            (self.me.kick_side, None)
        };
        self.pending.push_back((seq, input, aim));
        if self.pending.len() > MAX_PENDING {
            self.pending.pop_front();
        }
        self.prev_me = self.me.clone();
        if self.has_state && self.runs(self.my_tick() as u64) {
            let around = self.around_after(&self.me, self.pending.len() - 1);
            self.me.step(&input, aim, &around, &self.world, self.dt);
            self.world.keep_near([self.me.s]);
        }
        ClientMsg::Input {
            seq,
            input,
            target: target.unwrap_or(0),
        }
    }

    /// Where a kick pressed at `now_ms` goes and whom it hits on screen:
    /// the side from [`kick_aim`] and the closest rider in reach there,
    /// among the others where we reckon they are (moved on to our own time, see
    /// [`NetClient::others_now`]; for a moment they may be drawn a little off that, M43). The server takes that rider within
    /// [`crate::tuning::KICK_LEEWAY`]; if it picks another side anyway, its
    /// state wins at the next reconciliation.
    pub fn predict_kick(&self, steer: f32, now_ms: f64) -> (f32, Option<u32>) {
        let me = &self.me;
        let others: Vec<RiderView> = self
            .others_now(now_ms, self.my_tick())
            .into_iter()
            .filter(|r| r.mounted && !r.airborne)
            .collect();
        let aim = kick_aim(
            me.s,
            me.x,
            steer,
            me.thunder,
            others.iter().map(|r| (r.s, r.x)),
        );
        let target = others
            .iter()
            .map(|r| (r.id, signed_delta(me.s, r.s), r.x - me.x))
            .filter(|&(_, ds, dx)| in_kick_reach(ds, dx, aim, me.thunder))
            .min_by(|a, b| (a.1 * a.1 + a.2 * a.2).total_cmp(&(b.1 * b.1 + b.2 * b.2)))
            .map(|(id, ..)| id);
        (aim, target)
    }

    /// What the server will find around `me` (M42) `ticks` ticks after the
    /// newest snapshot: its pull and wake, and the room between the others.
    fn around_after(&self, me: &Rider, ticks: usize) -> Surroundings {
        if !me.is_grounded_rider() {
            return self.around;
        }
        let secs = ticks as f32 * self.dt;
        let bodies = self.near.iter().map(|o| o.after(me, secs));
        Surroundings {
            room: room_among(me.id, me.speed, self.dt, bodies),
            ..self.around
        }
    }

    /// The server tick our predicted rider is at: the newest snapshot plus
    /// the inputs it hasn't applied yet (one per tick).
    fn my_tick(&self) -> f64 {
        self.snapshots.back().map_or(0.0, |s| s.tick as f64) + self.pending.len() as f64
    }

    /// The (fractional) server tick other riders are drawn at, at `now_ms`.
    fn render_tick(&self, now_ms: f64) -> Option<f64> {
        self.clock_offset_ms?;
        Some((now_ms - self.lag_ms(now_ms)) / self.tick_ms())
    }

    /// Client time minus the server time others are drawn at, at `now_ms`.
    fn lag_ms(&self, now_ms: f64) -> f64 {
        let most = LAG_RATE * (now_ms - self.lag_at).max(0.0);
        self.lag_from + (self.lag_to - self.lag_from).clamp(-most, most)
    }

    /// How many ticks behind the server's clock (as we reckon it) other
    /// riders are drawn at `now_ms`.
    pub fn delay_ticks(&self, now_ms: f64) -> f64 {
        self.clock_offset_ms.map_or(0.0, |offset| {
            (self.lag_ms(now_ms) - offset) / self.tick_ms()
        })
    }

    /// Applies a snapshot received at client time `now_ms`; returns its events.
    pub fn on_snapshot(&mut self, mut snap: Snapshot, now_ms: f64) -> Vec<Event> {
        // Names are sent only once, so keep them even from a late snapshot.
        self.keep_names(std::mem::take(&mut snap.names));
        if self
            .snapshots
            .back()
            .is_some_and(|last| snap.tick <= last.tick)
        {
            return Vec::new(); // late or duplicate
        }
        self.standings = std::mem::take(&mut snap.standings);
        self.follow_race(&mut snap);
        self.track_clock(snap.tick, now_ms);
        let tick_before = self.has_state.then(|| self.my_tick());
        let me = self.replay(&snap);
        if self.spectator {
            // Interpolate the followed rider along with everyone else.
            snap.riders.insert(0, RiderView::from(&snap.you));
        }
        self.correct(me, now_ms);

        let events = snap.events.clone();
        if events.contains(&Event::Respawned { rider: self.my_id }) {
            self.steady.cut(self.my_id);
        }
        self.snapshots.push_back(snap);
        while self.snapshots.len() > SNAPSHOT_BUFFER {
            self.snapshots.pop_front();
        }
        if let Some(before) = tick_before {
            let hop = self.hop_left(now_ms) + before - self.my_tick();
            self.hop = if hop.abs() > HOP_MOST { 0.0 } else { hop };
            self.hop_at = now_ms;
        }
        events
    }

    /// Who is called what, and who is a bot.
    fn keep_names(&mut self, names: Vec<RiderInfo>) {
        for info in names {
            match info.name {
                Some(name) => self.names.insert(info.id, name),
                None => self.names.remove(&info.id),
            };
            if info.bot {
                self.bots.insert(info.id);
            } else {
                self.bots.remove(&info.id);
            }
        }
    }

    /// In a race: how it stands, and whether we are still in it.
    fn follow_race(&mut self, snap: &mut Snapshot) {
        if let Some(race) = &mut self.racing {
            if let Some(view) = snap.race.take() {
                race.view = view;
                race.at = snap.tick;
            }
            if snap.you.id != self.my_id && !self.spectator {
                // Our horse has left the race: from now on we watch.
                self.spectator = true;
                self.pending.clear();
                self.has_state = false;
            }
        }
    }

    /// Tracks the server clock by the snapshot of `tick`, smoothed against
    /// jitter, and how big the jitter is: others are drawn further back the
    /// bigger it is.
    fn track_clock(&mut self, tick: u64, now_ms: f64) {
        let sample = now_ms - tick as f64 * self.tick_ms();
        let (offset, smooth) = match self.clock_offset_ms {
            // The first, or the clock jumped: start over.
            None => (sample, false),
            Some(offset) if (sample - offset).abs() >= CLOCK_JUMP_MS => {
                self.late_since = None;
                (sample, false)
            }
            Some(offset) => {
                let off = sample - offset;
                self.jitter_ms += (off.abs().min(CLOCK_LATE_MS) - self.jitter_ms) * JITTER_RATE;
                if off < CLOCK_LATE_MS {
                    self.late_since = None;
                    (offset + off * 0.05, true)
                } else {
                    // Late: a hitch, unless it keeps happening. Either way
                    // the drawn time moves only gently (`LAG_RATE`).
                    let since = *self.late_since.get_or_insert(now_ms);
                    if now_ms - since >= CLOCK_LATE_FOR_MS {
                        self.late_since = None;
                        (sample, true)
                    } else {
                        (offset, true)
                    }
                }
            }
        };
        self.clock_offset_ms = Some(offset);
        let lag = offset + delay_for(self.jitter_ms, self.tick_ms()) * self.tick_ms();
        self.lag_from = if smooth { self.lag_ms(now_ms) } else { lag };
        self.lag_to = lag;
        self.lag_at = now_ms;
    }

    /// Our rider as the server has it, with the inputs replayed that it has
    /// not applied yet.
    fn replay(&mut self, snap: &Snapshot) -> Rider {
        self.around = Surroundings {
            room: Room::default(), // worked out for each tick
            ..snap.around
        };
        self.gaps = (snap.gap_ahead, snap.gap_behind);
        self.players = snap.players;
        let ack = snap.ack_seq;
        self.pending.retain(|&(seq, ..)| seq_is_after(seq, ack));
        self.keep_distance(ack, snap.waiting);
        self.near = Near::riders(snap, self.snapshots.back(), self.dt);
        let mut me = snap.you.clone();
        for (k, (_, input, aim)) in self.pending.iter().enumerate() {
            if self.runs(snap.tick + 1 + k as u64) {
                let around = self.around_after(&me, k);
                me.step(input, *aim, &around, &self.world, self.dt);
            }
        }
        me
    }

    /// Our rider is `me` from now on; what that moves it by is eased away in
    /// the picture, unless it is somewhere else altogether.
    fn correct(&mut self, me: Rider, now_ms: f64) {
        if !self.has_state
            || self.spectator
            || signed_delta(self.me.s, me.s).abs() > TELEPORT_DISTANCE
            || self.me.s - me.s > EASE_BACK_MOST_M
        {
            self.prev_me = me.clone();
            self.ease = (0.0, 0.0);
        } else if self.me.is_mounted() && me.is_mounted() {
            // The last tick moves along with the correction, and the picture
            // is as far behind it as it was before.
            let (ds, dx) = (me.s - self.me.s, me.x - self.me.x);
            let (s, x) = self.eased(now_ms);
            let left = self.eased_at + self.ease_ms - now_ms;
            self.ease = (s - ds, x - dx);
            self.eased_at = now_ms;
            // Drawn ahead of where we are: take it back slower than we ride.
            let back = self.ease.0.max(0.0);
            let pull = EASE_PULL * me.speed.max(0.0) as f64 / 1000.0; // m per ms
            let slowly = back / pull.max(1e-6);
            let new = ds.abs().max(dx.abs() as f64) >= EASE_NEW_M;
            if new {
                self.ease_until = now_ms + EASE_MAX_MS;
            }
            self.ease_ms = (if new { EASE_MS } else { left })
                .max(slowly)
                .min(self.ease_until - now_ms)
                .max(EASE_MIN_MS);
            self.prev_me.s += ds;
            self.prev_me.x += dx;
            self.prev_me.horse_s += ds;
            self.prev_me.horse_x += dx;
        }
        self.me = me;
        self.has_state = true;
    }

    /// Notes how our inputs reach the server (`waiting`, see [`Snapshot`]).
    /// When it has ridden on without us it has used numbers we haven't
    /// given yet: the next input gets one it will still wait for.
    fn keep_distance(&mut self, ack: u32, waiting: i8) {
        self.waiting.push_back(waiting);
        if self.waiting.len() > PACE_SNAPSHOTS {
            self.waiting.pop_front();
        }
        if waiting >= 0 {
            self.ahead += (self.pending.len() as f64 - self.ahead) * 0.05;
        } else if self.pending.is_empty() {
            let next = ack.wrapping_add(1 + self.ahead.round() as u32);
            if next.wrapping_sub(self.next_seq) as i32 >= STOOD_STILL_INPUTS {
                self.next_seq = next;
                self.skipped = true;
            }
        }
    }

    /// How fast to run our ticks (1: as the clock says), so that our inputs
    /// reach the server just in time (see [`PACE_STEP`]).
    pub fn pace(&self) -> f64 {
        let (Some(&least), Some(&last)) = (self.waiting.iter().min(), self.waiting.back()) else {
            return 1.0;
        };
        if self.spectator {
            1.0
        } else if least > 1 {
            1.0 - PACE_STEP
        } else if least < 0 && last < PACE_WAITING_MOST {
            1.0 + PACE_STEP
        } else {
            1.0
        }
    }

    /// Did we just go on from where the server is (asked once)? Then the
    /// time that went by is not to be ridden.
    pub fn take_skipped(&mut self) -> bool {
        std::mem::take(&mut self.skipped)
    }

    /// Everyone as drawn in the frame at client time `now_ms`: the
    /// [`NetClient::view`], but nobody goes backwards or hops (M43).
    /// Whoever fell through a broken bridge is drawn right there, in the river: a bit
    /// further on they would lie on the bridge.
    pub fn draw(&mut self, now_ms: f64, alpha: f32) -> Vec<RiderView> {
        let mut views = self.view(now_ms, alpha);
        for v in views.iter().filter(|v| !v.mounted) {
            if self.world.gap_at(v.s, v.x) {
                self.steady.cut(v.id);
            }
        }
        self.steady.apply(&mut views, now_ms);
        views
    }

    /// Where everyone is at client time `now_ms`, as well as we know: me
    /// first (blended between the last two predicted ticks by `alpha`), then
    /// other riders interpolated.
    pub fn view(&self, now_ms: f64, alpha: f32) -> Vec<RiderView> {
        if self.spectator {
            // The followed rider first; it may be missing from older snapshots
            // just after switching to someone who wasn't in view.
            let mut out = self.others_at(now_ms);
            match out.iter().position(|r| r.id == self.me.id) {
                Some(k) => out.swap(0, k),
                None => out.insert(0, RiderView::from(&self.me)),
            }
            return out;
        }
        let mut me = lerp_view(
            &RiderView::from(&self.prev_me),
            &RiderView::from(&self.me),
            alpha,
        );
        if me.mounted {
            let (ds, dx) = self.eased(now_ms);
            me.s += ds;
            me.x += dx;
            me.horse_s += ds;
            me.horse_x += dx;
        }
        let mut out = vec![me];
        // We are drawn between the last two predicted ticks.
        let shown = self.my_tick() - 1.0 + alpha as f64;
        out.extend(self.others_now(now_ms, shown));
        out
    }

    /// What is left at `now_ms` of `ease`.
    fn eased(&self, now_ms: f64) -> (f64, f32) {
        let left = (1.0 - (now_ms - self.eased_at) / self.ease_ms).clamp(0.0, 1.0);
        (self.ease.0 * left, self.ease.1 * left as f32)
    }

    /// What is left at `now_ms` of `hop` (ticks).
    fn hop_left(&self, now_ms: f64) -> f64 {
        let most = HOP_RATE * (now_ms - self.hop_at).max(0.0) / self.tick_ms();
        self.hop - self.hop.clamp(-most, most)
    }

    /// Other riders at `now_ms`, moved on from the (past) time they are
    /// interpolated at to server tick `my_tick`, where our predicted rider
    /// is (or on their way there, see [`HOP_RATE`]): at gallop the gap is 2-4 m, so without this a rider level with us
    /// would be drawn (and aimed at) a horse length behind.
    fn others_now(&self, now_ms: f64, my_tick: f64) -> Vec<RiderView> {
        let (others, at) = self.others_at_tick(now_ms);
        let lead =
            ((my_tick + self.hop_left(now_ms) - at) * self.dt as f64).clamp(0.0, MAX_LEAD_S) as f32;
        others.into_iter().map(|r| moved_on(r, lead)).collect()
    }

    fn tick_ms(&self) -> f64 {
        self.dt as f64 * 1000.0
    }

    fn others_at(&self, now_ms: f64) -> Vec<RiderView> {
        self.others_at_tick(now_ms).0
    }

    /// Other riders interpolated a little in the past (`delay_ticks`), and
    /// the server tick they are at.
    fn others_at_tick(&self, now_ms: f64) -> (Vec<RiderView>, f64) {
        let (Some(render_tick), Some(newest), Some(oldest)) = (
            self.render_tick(now_ms),
            self.snapshots.back(),
            self.snapshots.front(),
        ) else {
            return (Vec::new(), 0.0);
        };
        if render_tick >= newest.tick as f64 {
            return (newest.riders.clone(), newest.tick as f64);
        }
        if render_tick <= oldest.tick as f64 {
            return (oldest.riders.clone(), oldest.tick as f64);
        }
        for (a, b) in self.snapshots.iter().zip(self.snapshots.iter().skip(1)) {
            if (a.tick as f64..=b.tick as f64).contains(&render_tick) {
                let t = (render_tick - a.tick as f64) / (b.tick - a.tick) as f64;
                return (blend_views(&a.riders, &b.riders, t as f32), render_tick);
            }
        }
        (newest.riders.clone(), newest.tick as f64)
    }
}

/// Another horse near us, as the newest snapshot has it, and what it is doing.
#[derive(Debug, Clone, Copy)]
struct Near {
    id: u32,
    s: f64,
    x: f32,
    speed: f32,
    /// How fast its speed changes (m/s²) and it moves sideways (m/s): since
    /// the snapshot before.
    gain: f32,
    side: f32,
}

impl Near {
    /// Those in `snap` close enough to matter before the next few snapshots.
    fn riders(snap: &Snapshot, before: Option<&Snapshot>, dt: f32) -> Vec<Self> {
        let solid = |r: &&RiderView| r.mounted && !r.airborne;
        let close = |r: &&RiderView| signed_delta(snap.you.s, r.s).abs() < 2.0 * HOLD_LOOK;
        // (Older than a few ticks, it says little about now.)
        let before = before
            .map(|b| (b, (snap.tick - b.tick) as f32 * dt))
            .filter(|&(_, secs)| secs <= TREND_S);
        (snap.riders.iter().filter(solid).filter(close))
            .map(|r| {
                let was = before.and_then(|(b, secs)| {
                    let was = b.riders.iter().find(|o| o.id == r.id);
                    was.filter(|o| solid(o)).map(|o| (o, secs))
                });
                let (gain, side) = was.map_or((0.0, 0.0), |(o, secs)| {
                    ((r.speed - o.speed) / secs, (r.x - o.x) / secs)
                });
                Self {
                    id: r.id,
                    s: r.s,
                    x: r.x,
                    speed: r.speed,
                    gain: if gain > 2.0 * ACCELERATION {
                        0.0 // a boost: at once, and it doesn't go on
                    } else {
                        gain.max(-BRAKE_DECELERATION)
                    },
                    side: side.clamp(-TREND_SIDE, TREND_SIDE),
                }
            })
            .collect()
    }

    /// Where it will be, `secs` seconds on, seen from `me`: it goes on as it
    /// does for [`TREND_S`], then straight on.
    fn after(&self, me: &Rider, secs: f32) -> Body {
        let trend = secs.min(TREND_S);
        let speed = (self.speed + self.gain * trend).max(0.0);
        let ridden = (self.speed + speed) * 0.5 * trend + speed * (secs - trend);
        Body {
            id: self.id,
            ahead: signed_delta(me.s, self.s) + ridden,
            aside: self.x + self.side * trend - me.x,
            speed,
        }
    }
}

/// How many ticks back others are drawn when snapshots arrive `jitter_ms`
/// from when expected, on average: [`INTERPOLATION_DELAY_TICKS`] on a steady
/// line, more on a shaky one, up to [`MAX_DELAY_TICKS`].
pub fn delay_for(jitter_ms: f64, tick_ms: f64) -> f64 {
    (INTERPOLATION_DELAY_TICKS + JITTER_DELAY * jitter_ms / tick_ms)
        .clamp(INTERPOLATION_DELAY_TICKS, MAX_DELAY_TICKS)
}

/// A rider view `t` seconds on: a mounted rider at their speed; a loose
/// horse coasting to a stop. (The person on foot stays: where they run
/// isn't known from the view.)
fn moved_on(mut r: RiderView, t: f32) -> RiderView {
    if r.mounted {
        let d = (r.speed * t) as f64;
        r.s += d;
        r.horse_s += d;
    } else {
        let v = r.horse_speed;
        let rolls = t.min(v / HORSE_STOP_DECELERATION);
        r.horse_s += (v * rolls - 0.5 * HORSE_STOP_DECELERATION * rolls * rolls) as f64;
    }
    r
}

/// `true` if sequence number `a` comes after `b` (handles wrap-around).
pub fn seq_is_after(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

/// Blends two views of the same rider; teleports and respawns are not blended.
pub fn lerp_view(a: &RiderView, b: &RiderView, t: f32) -> RiderView {
    let moved = signed_delta(a.s, b.s).abs();
    if !a.mounted && b.mounted && moved > RESPAWN_DISTANCE {
        return *b;
    }
    let along = |from: f64, to: f64| {
        let d = signed_delta(from, to);
        if d.abs() > TELEPORT_DISTANCE {
            to
        } else {
            from + (d * t) as f64
        }
    };
    let lerp = |from: f32, to: f32| from + (to - from) * t;
    RiderView {
        s: along(a.s, b.s),
        x: if moved > TELEPORT_DISTANCE {
            b.x
        } else {
            lerp(a.x, b.x)
        },
        speed: lerp(a.speed, b.speed),
        horse_s: along(a.horse_s, b.horse_s),
        horse_x: lerp(a.horse_x, b.horse_x),
        horse_speed: lerp(a.horse_speed, b.horse_speed),
        height: lerp(a.height, b.height),
        ..*b
    }
}

/// Blends two lists of riders by id. Riders only in `cur` are shown as-is.
pub fn blend_views(prev: &[RiderView], cur: &[RiderView], t: f32) -> Vec<RiderView> {
    cur.iter()
        .map(|b| match prev.iter().find(|a| a.id == b.id) {
            Some(a) => lerp_view(a, b, t),
            None => *b,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PROTOCOL_VERSION;
    use crate::sim::Sim;
    use crate::tuning::{
        CANTER_SPEED, GALLOP_SPEED, HORSE_LENGTH, PULL_MAX, SHIELD_TIME, SLIPSTREAM_BOOST,
        TROT_SPEED,
    };

    const SEED: u32 = 6;

    /// The test world, without orbs, mud, falling trees and rocks or cattle: those
    /// are decided by the server alone (like being kicked), so they would
    /// break exact matches. Rocks, cliffs, rain and bridges stay: those are
    /// predicted.
    fn world() -> World {
        let mut chunk = (*World::generate(SEED as u64).chunk(0)).clone();
        chunk.orbs.clear();
        chunk.hazards.sites.clear();
        chunk.hazards.stampedes.clear();
        let rocks = chunk
            .obstacles
            .iter()
            .copied()
            .filter(|o| o.kind == crate::obstacles::ObstacleKind::Rock)
            .collect();
        World::from_chunk(chunk).with_obstacles(rocks)
    }

    fn welcome(id: u32) -> Welcome {
        Welcome {
            protocol: PROTOCOL_VERSION,
            world_id: 1,
            rider_id: id,
            session_token: [0; 16],
            world_seed: SEED,
            tick_rate: 20,
            name: None,
            spectator: false,
        }
    }

    /// Varied input: analog steering (quantized like the client does),
    /// bursts of brake pumping, and kick and jump presses now and then.
    fn input_for(tick: u32) -> Input {
        let mut buttons = 0;
        if tick % 80 < 20 && tick.is_multiple_of(3) {
            buttons |= Input::BRAKE;
        }
        if tick.is_multiple_of(29) {
            buttons |= Input::KICK;
        }
        if tick % 47 == 5 {
            buttons |= Input::JUMP;
        }
        Input {
            steer: Input::quantize_steer(((tick % 23) as f32 / 11.0) - 1.0),
            buttons,
        }
    }

    fn snapshot_of(sim: &Sim, id: u32, ack_seq: u32) -> Snapshot {
        let i = sim.index_of(id).unwrap();
        Snapshot {
            tick: sim.tick,
            ack_seq,
            waiting: 0,
            around: sim.surroundings(i),
            you: sim.riders[i].clone(),
            riders: sim
                .riders
                .iter()
                .filter(|r| r.id != id)
                .map(RiderView::from)
                .collect(),
            events: vec![],
            players: 1,
            gap_ahead: sim.gaps(i).0,
            gap_behind: sim.gaps(i).1,
            orbs_taken: sim.taken_orbs().collect(),
            entities: sim.entities.clone(),
            names: vec![],
            standings: Default::default(),
            race: None,
        }
    }

    /// Two players and a bot in a race, and the first one's client.
    fn racing() -> (crate::race::Race, Sim, NetClient) {
        let rules = crate::race::RaceRules::new(1, 3);
        let (race, sim) = crate::race::Race::new(rules, 5, 20, &[8, 9], 1);
        let client = NetClient::race(RaceStart {
            seed: 5,
            tick_rate: 20,
            rider_id: 8,
            race: race.view(),
        });
        (race, sim, client)
    }

    #[test]
    fn prediction_is_exact_through_the_countdown_of_a_race() {
        let (mut race, mut sim, mut client) = racing();
        assert_eq!(client.race_view().unwrap().countdown, 5.0);
        let latency = 4;
        let mut in_flight: VecDeque<(u32, Input)> = VecDeque::new();
        let mut predicted = Vec::new();
        race.step(&mut sim, &[Input::default(); 3], &[]);
        client.on_snapshot(snapshot_of(&sim, 8, 0), 0.0);
        for tick in 0..160 {
            let ClientMsg::Input { seq, input, .. } =
                client.step(input_for(tick), tick as f64 * 50.0)
            else {
                unreachable!()
            };
            predicted.push(client.me().clone());
            in_flight.push_back((seq, input));
            if in_flight.len() > latency {
                let (seq, input) = in_flight.pop_front().unwrap();
                let others = Input::default();
                race.step(&mut sim, &[input, others, others], &[]);
                assert_eq!(sim.riders[0], predicted[seq as usize - 1], "tick {tick}");
                let mut snap = snapshot_of(&sim, 8, seq);
                snap.race = Some(race.view());
                client.on_snapshot(snap, tick as f64 * 50.0);
            }
        }
        // On the grid until GO, then away (the input brakes just then): our
        // own clock runs with our rider.
        assert_eq!(predicted[98].s, predicted[0].s);
        assert!(predicted[155].s > predicted[0].s + 10.0);
        let view = client.race_view().unwrap();
        assert_eq!(view.countdown, 0.0);
        assert!((view.time - race.view().time - latency as f32 * 0.05).abs() < 1e-3);
    }

    #[test]
    fn joining_during_a_race_we_watch_from_the_start() {
        let (race, sim, _) = racing();
        let mut client = NetClient::race(RaceStart {
            seed: 5,
            tick_rate: 20,
            rider_id: 0,
            race: race.view(),
        });
        assert!(client.spectator);
        client.on_snapshot(snapshot_of(&sim, 9, 0), 0.0);
        assert_eq!(client.view(0.0, 1.0)[0].id, 9, "the rider followed first");
        assert!(client.race_view().unwrap().lines.iter().all(|l| l.id != 0));
    }

    #[test]
    fn after_the_finish_the_server_steers_and_then_we_watch() {
        let (mut race, mut sim, mut client) = racing();
        let idle = Input::default();
        while race.waiting() {
            race.step(&mut sim, &[idle; 3], &[]);
        }
        sim.riders[0].respawn(race.view().rules.line(1) - 1.0, 0.0);
        sim.riders[0].set_pace(GALLOP_SPEED);
        race.step(&mut sim, &[idle; 3], &[]);
        assert!(race.has_finished(8));
        let mut snap = snapshot_of(&sim, 8, 0);
        snap.race = Some(race.view());
        client.on_snapshot(snap, 0.0);
        let left = Input {
            steer: -127,
            buttons: Input::KICK,
        };
        let sent = client.step(left, 0.0);
        assert!(matches!(sent, ClientMsg::Input { input, .. } if input == idle));
        // Our horse is gone: the snapshots follow rider 9.
        race.retire(&mut sim, 8);
        race.step(&mut sim, &[idle; 2], &[]);
        client.on_snapshot(snapshot_of(&sim, 9, 0), 50.0);
        assert!(client.spectator);
        assert_eq!(client.view(50.0, 0.0)[0].id, 9);
        assert_eq!(client.me().id, 9);
    }

    /// Server applies each input `latency` ticks after the client predicted
    /// it; after reconciliation the client must agree exactly with where the
    /// server ends up once it has applied the same inputs. Rider `id` gets
    /// `mine(tick)`; every other rider gets `others`. Returns the predictions.
    fn assert_prediction_is_exact(
        sim: Sim,
        id: u32,
        mine: impl Fn(u32) -> Input,
        others: Input,
        ticks: u32,
    ) -> Vec<Rider> {
        assert_prediction_is_exact_with_latency(sim, id, mine, others, ticks, 4)
    }

    /// With `latency` 0 every input is predicted with the very surroundings
    /// (pull, wake) the server steps it with, so even changing ones match.
    fn assert_prediction_is_exact_with_latency(
        mut sim: Sim,
        id: u32,
        mine: impl Fn(u32) -> Input,
        others: Input,
        ticks: u32,
        latency: usize,
    ) -> Vec<Rider> {
        let me = sim.index_of(id).unwrap();
        let mut client = NetClient::new(&welcome(id));
        client.world = sim.world.clone();
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);

        let mut in_flight: VecDeque<(u32, Input)> = VecDeque::new();
        let mut predicted = Vec::new();
        for tick in 0..ticks {
            let ClientMsg::Input { seq, input, .. } = client.step(mine(tick), tick as f64 * 50.0)
            else {
                unreachable!()
            };
            predicted.push(client.me().clone());
            in_flight.push_back((seq, input));
            if in_flight.len() > latency {
                let (seq, input) = in_flight.pop_front().unwrap();
                let mut inputs = vec![others; sim.riders.len()];
                inputs[me] = input;
                sim.step(&inputs);
                // Server state after input `seq` must equal the client's prediction for it.
                assert_eq!(sim.riders[me], predicted[seq as usize - 1], "tick {tick}");
                client.on_snapshot(snapshot_of(&sim, id, seq), tick as f64 * 50.0);
            }
        }
        predicted
    }

    #[test]
    fn prediction_matches_server_after_reconciliation() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(10.0, 0.0);
        let predicted = assert_prediction_is_exact(sim, id, input_for, Input::default(), 400);
        assert!(predicted.last().unwrap().odometer > 150.0);
        // The kicks and jumps really happened (and were predicted exactly).
        assert!(predicted.iter().any(|r| r.kicking));
        assert!(predicted.iter().any(|r| r.airborne));
    }

    #[test]
    fn prediction_stays_exact_5000_km_down_the_road() {
        // f64 positions (M16 D): ticks and replays far from the start line
        // land on the same spot, to the bit.
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(5_000_000.0, 0.0);
        let predicted = assert_prediction_is_exact(sim, id, input_for, Input::default(), 400);
        let moved = predicted.last().unwrap().s - 5_000_000.0;
        assert!(moved > 150.0, "{moved}");
    }

    #[test]
    fn prediction_is_exact_while_drafting() {
        // The rider ahead rides as fast as the slipstream carries us, so
        // we stay in it (prediction uses the newest snapshot's slipstream).
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(20.0, 0.0);
        sim.add_rider_at(24.0, 0.0);
        for r in &mut sim.riders {
            r.speed = CANTER_SPEED;
        }
        sim.riders[0].hold_pace(CANTER_SPEED);
        sim.riders[1].hold_pace(CANTER_SPEED * (1.0 + SLIPSTREAM_BOOST));
        assert!(sim.wake(0) > 0);
        // (Long enough to fill the charge, and all on the 200 m start
        // straight: in a bend the two drift apart and the wake changes
        // within the latency.)
        let none = Input::default();
        let predicted = assert_prediction_is_exact(sim, id, |_| none, none, 150);
        assert!(predicted.last().unwrap().speed > CANTER_SPEED * 1.05);
        assert_eq!(predicted.last().unwrap().tow, 1.0);
    }

    #[test]
    fn prediction_holds_us_behind_a_horse_as_the_server_does() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(20.0, 0.0);
        sim.add_rider_at(27.0, 0.0);
        for r in &mut sim.riders {
            r.speed = GALLOP_SPEED;
        }
        let mut client = NetClient::new(&welcome(id));
        client.world = sim.world.clone();
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
        // 4 ticks of latency, on the 200 m start straight.
        let mut predicted = VecDeque::new();
        let (mut held, mut off) = (0, 0.0);
        for tick in 0..120 {
            let now = tick as f64 * 50.0;
            client.step(Input::default(), now);
            predicted.push_back(client.me().clone());
            if predicted.len() <= 4 {
                continue;
            }
            sim.step(&[Input::default(); 2]);
            let (me, was) = (&sim.riders[0], predicted.pop_front().unwrap());
            assert!(
                (me.s - was.s).abs() < 0.05,
                "tick {tick}: {} {}",
                me.s,
                was.s
            );
            assert_eq!(me.x, was.x);
            off = (me.s - was.s).abs();
            let front = signed_delta(me.s, sim.riders[1].s);
            held += u32::from(front < HORSE_LENGTH + 0.2);
            client.on_snapshot(snapshot_of(&sim, id, tick - 3), now);
        }
        assert!(off < 0.01, "{off}");
        assert!(held > 60, "{held}");
        assert!(signed_delta(sim.riders[0].s, sim.riders[1].s) > HORSE_LENGTH - 0.05);
    }

    #[test]
    fn prediction_is_exact_through_a_tow_charge_and_slingshot() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        sim.add_rider_at(105.0, 0.0);
        for r in &mut sim.riders {
            r.speed = GALLOP_SPEED;
        }
        // Sit in the wake for 2 s (the brake holding us back just enough
        // for the tow to keep us there, then creeping back), then steer out.
        sim.riders[0].brake_level = 1.0 / 6.0;
        sim.riders[0].brake_hold = 2.0;
        let mine = |tick: u32| Input {
            steer: if tick < 40 { 0 } else { 90 },
            buttons: 0,
        };
        let ahead = Input::default();
        let predicted = assert_prediction_is_exact_with_latency(sim, id, mine, ahead, 80, 0);
        assert!(predicted[39].tow > 0.9, "{}", predicted[39].tow);
        assert!(predicted.iter().any(|r| r.slingshot > 0.0));
    }

    #[test]
    fn prediction_is_exact_while_casting_spells() {
        use crate::magic::Spell;
        for spell in Spell::ALL {
            let mut sim = Sim::new(world(), 1, 20);
            let id = sim.add_rider_at(100.0, 0.0);
            // Out of kick reach, and shielded against the lasso: hits (and
            // their points) come from the server only.
            sim.add_rider_at(100.5, 7.0);
            sim.riders[1].shield = SHIELD_TIME;
            sim.riders[0].held = Some(spell);
            let mine = |tick: u32| Input {
                buttons: match tick {
                    3 => Input::MAGIC,
                    6 => Input::KICK,
                    _ => 0,
                },
                ..Default::default()
            };
            let predicted = assert_prediction_is_exact(sim, id, mine, Input::default(), 120);
            assert!(
                predicted
                    .iter()
                    .all(|r| r.held.is_none() || r.held == Some(spell))
            );
            assert_eq!(predicted.last().unwrap().held, None, "{spell:?}");
        }
    }

    #[test]
    fn prediction_is_exact_over_rocks_pads_ramps_and_cliffs() {
        use crate::obstacles::Obstacle;
        use crate::world::Segment;
        let flat = Segment {
            curve: 0.0,
            height: 0.0,
        };
        let world = World::from_segments(vec![flat; 1000])
            .with_cliff(60, 7.0)
            .with_obstacles(vec![
                Obstacle::rock(150.0, 0.0),
                Obstacle::pad(200.0, 0.0),
                Obstacle::ramp(360.0, 0.0),
                Obstacle::rock(620.0, 0.4),
            ]);
        let mut sim = Sim::new(world, 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        // Full speed, then pumping the brake down to a trot (recorded on a
        // copy, like a bot would press).
        let mut copy = sim.clone();
        let inputs: Vec<Input> = (0..900)
            .map(|tick| {
                let press = tick > 440 && copy.riders[0].brake_press_for(TROT_SPEED, 0.1);
                let input = Input {
                    buttons: if press { Input::BRAKE } else { 0 },
                    ..Default::default()
                };
                copy.step(&[input]);
                input
            })
            .collect();
        let gallop = |tick: u32| inputs[(tick as usize).min(899)];
        let predicted = assert_prediction_is_exact(sim, id, gallop, Input::default(), 900);
        // Thrown by a rock, flew off the cliff, stumbled over a rock at trot.
        assert!(predicted.iter().any(|r| !r.is_mounted()));
        assert!(predicted.iter().any(|r| r.launch.is_some()));
        assert!(predicted.iter().any(|r| r.stumble > 0.0));
        // Two flights (cliff, ramp), each started on a tick of its own.
        let launches = predicted
            .windows(2)
            .filter(|p| p[0].launch.is_none() && p[1].launch.is_some())
            .count();
        assert_eq!(launches, 2);
    }

    #[test]
    fn prediction_is_exact_in_rain_and_through_a_broken_bridge() {
        use crate::hazards::{Bridge, Hazards, Rain};
        use crate::world::Segment;
        let bend = |curve: f32| Segment { curve, height: 0.0 };
        let mut segments = vec![bend(0.0); 1000];
        for s in &mut segments[30..70] {
            *s = bend(1.0 / 300.0);
        }
        let world = World::from_segments(segments).with_hazards(Hazards {
            rain: vec![Rain {
                s: 100.0,
                length: 300.0,
            }],
            bridges: vec![Bridge {
                s: 500.0,
                length: 7.0,
                beam_min: 4.0,
                beam_max: 5.4,
            }],
            ..Default::default()
        });
        let mut sim = Sim::new(world, 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        // Inputs that hold the centre line through the wet bend, recorded
        // on a copy (steering against the push, which the rain makes
        // stronger), then straight on into the hole.
        let mut copy = sim.clone();
        let inputs: Vec<Input> = (0..600)
            .map(|_| {
                let r = &copy.riders[0];
                let steer = if r.s < 450.0 {
                    (-r.x * 0.8).clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                let press = r.s < 450.0 && r.brake_press_for(GALLOP_SPEED * 0.75, 0.1);
                let input = Input {
                    steer: Input::quantize_steer(steer),
                    buttons: if press { Input::BRAKE } else { 0 },
                };
                copy.step(&[input]);
                input
            })
            .collect();
        let ride = |tick: u32| inputs[(tick as usize).min(599)];
        // (Stops before the server gives a fresh horse: respawns are its call.)
        let predicted = assert_prediction_is_exact(sim, id, ride, Input::default(), 480);
        // Rode through the rain, then fell into the hole.
        assert!(predicted.iter().any(|r| r.s > 400.0 && r.is_mounted()));
        assert!(predicted.iter().any(|r| !r.is_mounted()));
    }

    #[test]
    fn a_correction_is_eased_into_the_picture() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        let right = Input {
            steer: 127,
            buttons: 0,
        };
        let mut client = NetClient::new(&welcome(id));
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
        let mut now = 0.0;
        for seq in 1..=40 {
            now += 50.0;
            client.step(Input::default(), now);
            sim.step(&[Input::default()]);
            client.on_snapshot(snapshot_of(&sim, id, seq), now);
        }
        let exact = client.view(now, 1.0)[0].s;
        assert!((exact - client.me().s).abs() < 1e-9, "nothing to ease yet");
        // An input is late: the server rides a tick we didn't know of.
        sim.step(&[right]);
        client.on_snapshot(snapshot_of(&sim, id, 40), now);
        let ahead = client.me().s - exact;
        assert!(ahead > 0.4, "a tick further on: {ahead}");
        let drawn = |at: f64| client.view(at, 1.0)[0];
        assert!(
            (drawn(now).s - exact).abs() < 1e-6,
            "the picture doesn't jump"
        );
        let half = drawn(now + EASE_MS / 2.0);
        assert!((half.s - exact - ahead / 2.0).abs() < 1e-3);
        assert!((half.x - client.me().x / 2.0).abs() < 1e-3);
        assert_eq!(drawn(now + EASE_MS).s, client.me().s);
    }

    #[test]
    fn prediction_is_exact_with_pull() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        sim.add_rider_at(1000.0, 0.0);
        assert_eq!(sim.pull(0), 1.0 + PULL_MAX);
        let gallop = |_| Input::default();
        let predicted = assert_prediction_is_exact(sim, id, gallop, Input::default(), 140);
        assert!(predicted.last().unwrap().speed > GALLOP_SPEED * 1.2);
    }

    #[test]
    fn own_kick_and_jump_start_without_waiting_for_the_server() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        let mut client = NetClient::new(&welcome(id));
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
        client.step(
            Input {
                buttons: Input::KICK,
                ..Default::default()
            },
            0.0,
        );
        assert!(client.me().kicking);
        for _ in 0..10 {
            client.step(Input::default(), 0.0);
        }
        client.step(
            Input {
                buttons: Input::JUMP,
                ..Default::default()
            },
            0.0,
        );
        assert!(client.me().airborne);
        // A snapshot that hasn't seen these inputs yet keeps the prediction.
        sim.tick += 1;
        client.on_snapshot(snapshot_of(&sim, id, 0), 50.0);
        assert!(client.me().airborne);
    }

    #[test]
    fn predicted_kick_aims_at_a_rider_alongside() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        sim.add_rider_at(100.0, -1.5);
        let mut client = NetClient::new(&welcome(id));
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
        // Steering right, but the only rider in reach is on the left.
        client.step(
            Input {
                steer: 127,
                buttons: Input::KICK,
            },
            0.0,
        );
        assert_eq!(client.me().kick_side, -1.0);
    }

    #[test]
    fn server_correction_wins_over_prediction() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        let mut client = NetClient::new(&welcome(id));
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
        client.step(Input::default(), 0.0);
        // Meanwhile on the server, someone knocked us off.
        sim.riders[0].knock_off();
        sim.tick += 1;
        client.on_snapshot(snapshot_of(&sim, id, 0), 50.0);
        assert!(!client.me().is_mounted());
    }

    #[test]
    fn others_are_interpolated_between_snapshots() {
        let mut sim = Sim::new(world(), 1, 20);
        let me = sim.add_rider_at(0.0, 0.0);
        sim.add_rider_at(50.0, 0.0);
        sim.riders[1].speed = 20.0;
        let mut client = NetClient::new(&welcome(me));
        for k in 0..6 {
            client.on_snapshot(snapshot_of(&sim, me, 0), k as f64 * 50.0);
            sim.step(&[Input::default(), Input::default()]);
        }
        // Snapshots for ticks 0..=5 arrived at 0..250 ms. At 250 ms we draw
        // tick 3 (two ticks behind the newest); halfway to the next tick at
        // 275 ms. (Then moved on to our own time: see the next test.)
        let at = |ms: f64| client.others_at(ms)[0].s;
        let s3 = client.snapshots[3].riders[0].s;
        let s4 = client.snapshots[4].riders[0].s;
        assert!((at(250.0) - s3).abs() < 0.01);
        assert!((at(275.0) - (s3 + s4) / 2.0).abs() < 0.01);
        assert_eq!(client.view(275.0, 1.0)[0].id, me);
    }

    #[test]
    fn others_are_drawn_moved_on_to_our_own_time() {
        // On the server we gallop level with B. Each input reaches the
        // server two ticks after we predicted it, so we are drawn 2 ticks
        // ahead of the newest snapshot, and others are interpolated 2 ticks
        // behind it: 0.2 s, 4.4 m at gallop.
        let mut sim = Sim::new(world(), 1, 20);
        let me = sim.add_rider_at(100.0, 0.0);
        let b = sim.add_rider_at(100.0, 1.5);
        for r in &mut sim.riders {
            r.speed = GALLOP_SPEED;
        }
        let mut client = NetClient::new(&welcome(me));
        client.on_snapshot(snapshot_of(&sim, me, 0), 0.0);
        let mut in_flight = VecDeque::new();
        let mut now = 0.0;
        for tick in 1..=40 {
            now = tick as f64 * 50.0;
            let ClientMsg::Input { seq, input, .. } = client.step(Input::default(), now) else {
                unreachable!()
            };
            in_flight.push_back((seq, input));
            if in_flight.len() > 2 {
                let (seq, input) = in_flight.pop_front().unwrap();
                sim.step(&[input, Input::default()]);
                client.on_snapshot(snapshot_of(&sim, me, seq), now);
            }
        }
        let view = client.view(now, 1.0);
        let drawn = signed_delta(view[0].s, view[1].s);
        assert!(drawn.abs() < 0.3, "B drawn {drawn} m from level");
        // Interpolated alone, B would be drawn a horse length behind.
        let behind = signed_delta(view[0].s, client.others_at(now)[0].s);
        assert!(behind < -3.0, "{behind}");
        // So a kick goes at B, and names B for the server.
        assert_eq!(client.predict_kick(0.0, now), (1.0, Some(b)));
    }

    /// A line to the server: snapshot k is sent at k × 50 ms and arrives
    /// `late(k)` ms later (in order, as over TCP). Feeds `client` a rider
    /// galloping and weaving beside us for `ticks` ticks from `sim`, drawing
    /// a frame every 1/60 s; calls `frame(client, now)` on each. `clock`:
    /// the client's time (ms), carried from one call to the next.
    fn ride_line(
        client: &mut NetClient,
        sim: &mut Sim,
        clock: &mut f64,
        me: u32,
        ticks: u32,
        late: impl Fn(u32) -> f64,
        mut frame: impl FnMut(&NetClient, f64),
    ) {
        let start = sim.tick as u32;
        let tick_ms = client.tick_ms();
        let mut arrived = 0.0_f64;
        let mut queue = VecDeque::new();
        for k in start..start + ticks {
            arrived = arrived.max(k as f64 * tick_ms + late(k));
            sim.riders[1].x = 2.0 * (k as f32 * 0.2).sin();
            queue.push_back((arrived, snapshot_of(sim, me, 0)));
            sim.step(&[Input::default(), Input::default()]);
        }
        let first = clock.max(start as f64 * tick_ms);
        let mut now = first;
        while let Some(&(at, _)) = queue.back() {
            while queue.front().is_some_and(|(at, _)| *at <= now) {
                let (at, snap) = queue.pop_front().unwrap();
                client.on_snapshot(snap, at.max(first)); // time doesn't go back
            }
            frame(client, now);
            now += 1000.0 / 60.0;
            if queue.is_empty() && now > at {
                break;
            }
        }
        *clock = now;
    }

    fn line_rider() -> (Sim, u32, NetClient, f64) {
        let mut sim = Sim::new(world(), 1, 20);
        let me = sim.add_rider_at(0.0, 0.0);
        sim.add_rider_at(20.0, 0.0);
        sim.riders[1].speed = GALLOP_SPEED;
        let client = NetClient::new(&welcome(me));
        (sim, me, client, 0.0)
    }

    /// Lateness on a shaky line: 0-`most` ms, the same every run.
    fn shaky(most: f32) -> impl Fn(u32) -> f64 {
        move |k| crate::rng::Rng::new(k as u64 * 7 + 1).range(0.0, most) as f64
    }

    /// The most (m) a drawn position went back from one frame to the next.
    fn worst_step_back(positions: &[f64]) -> f64 {
        (positions.windows(2))
            .map(|w| w[0] - w[1])
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_hitch_doesnt_draw_others_backwards() {
        // One snapshot comes 400 ms late (a hitch on the way, or in the
        // page); the ones behind it arrive with it.
        let (mut sim, me, mut client, mut clock) = line_rider();
        let hitch = |k: u32| if k == 60 { 400.0 } else { 0.0 };
        let mut drawn = Vec::new();
        ride_line(
            &mut client,
            &mut sim,
            &mut clock,
            me,
            200,
            hitch,
            |c, now| {
                if let Some(b) = c.others_at(now).first() {
                    drawn.push(b.s);
                }
            },
        );
        let back = worst_step_back(&drawn);
        assert!(back < 1e-9, "drawn {back} m back");
        assert!(drawn.last().unwrap() - drawn[0] > 100.0, "and on it rides");
    }

    #[test]
    fn others_dont_hop_when_an_input_comes_late_or_is_let_go() {
        // The input of tick 60 comes a tick late, so the server repeats the
        // one before; at tick 90 it lets two waiting inputs go at once.
        let (mut sim, me, _, _) = line_rider();
        let mut client = NetClient::new(&welcome(me));
        client.on_snapshot(snapshot_of(&sim, me, 0), 0.0);
        let mut ack = 0;
        let mut drawn = Vec::new();
        for k in 1..=160u32 {
            let at = k as f64 * 50.0;
            client.step(Input::default(), at);
            sim.step(&vec![Input::default(); sim.riders.len()]);
            ack = match k {
                0..=3 | 60 => ack,
                90 => ack + 3,
                _ => ack + 1,
            };
            client.on_snapshot(snapshot_of(&sim, me, ack), at);
            for f in 0..3 {
                let now = at + f as f64 * 50.0 / 3.0;
                drawn.push(client.view(now, f as f32 / 3.0)[1].s);
            }
        }
        let steps: Vec<f64> = drawn[90..].windows(2).map(|w| w[1] - w[0]).collect();
        let usual = steps[steps.len() - 1];
        for d in steps {
            assert!(
                (d / usual - 1.0).abs() < 0.6,
                "a step of {d} m, not {usual}"
            );
        }
    }

    #[test]
    fn a_respawn_close_by_cuts_instead_of_sliding() {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        let there = RiderView::from(&sim.riders[0]);
        sim.riders[0].knock_off();
        let on_foot = RiderView {
            s: 112.0,
            ..RiderView::from(&sim.riders[0])
        };
        assert_eq!(on_foot.id, id);
        assert_eq!(lerp_view(&on_foot, &there, 0.3).s, 100.0);
        // Remounting where they stand is blended as ever.
        let near = RiderView {
            s: 101.0,
            ..on_foot
        };
        assert!((lerp_view(&near, &there, 0.5).s - 100.5).abs() < 1e-4);
    }

    #[test]
    fn a_big_correction_slows_our_rider_never_draws_them_backwards() {
        for pulled_back in [1.0, 3.0, 6.0, 9.0] {
            let mut sim = Sim::new(world(), 1, 20);
            let id = sim.add_rider_at(100.0, 0.0);
            let mut client = NetClient::new(&welcome(id));
            client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
            let mut tick_at = 0.0;
            for seq in 1..=60 {
                tick_at += 50.0;
                client.step(Input::default(), tick_at);
                sim.step(&[Input::default()]);
                client.on_snapshot(snapshot_of(&sim, id, seq), tick_at);
            }
            // The server has us further back than we predicted.
            tick_at += 50.0;
            client.step(Input::default(), tick_at);
            sim.step(&[Input::default()]);
            let mut snap = snapshot_of(&sim, id, 61);
            snap.you.s -= pulled_back;
            snap.you.horse_s -= pulled_back;
            client.on_snapshot(snap, tick_at);
            // Frames at 60 Hz for a second and a half, a tick every 50 ms.
            let mut drawn = vec![client.view(tick_at, 0.0)[0].s];
            let mut now = tick_at;
            let end = tick_at + 1500.0;
            while now < end {
                now += 1000.0 / 60.0;
                while now - tick_at >= 50.0 {
                    tick_at += 50.0;
                    client.step(Input::default(), tick_at);
                }
                let alpha = ((now - tick_at) / 50.0) as f32;
                let me = client.view(now, alpha)[0];
                assert!(
                    (me.s - me.horse_s).abs() < 1e-9,
                    "the horse goes with its rider"
                );
                drawn.push(me.s);
            }
            let back = worst_step_back(&drawn);
            assert!(back < 1e-6, "{pulled_back} m: drawn {back} m back");
            let caught_up = client.view(now, 1.0)[0].s - client.me().s;
            assert!(
                caught_up.abs() < 1e-6,
                "{pulled_back} m: {caught_up} m off after the fade"
            );
        }
    }

    /// A client with one snapshot of a rider alone on the road, and the
    /// snapshot to send on: the server stands still, only its ticks go on.
    fn steady() -> (NetClient, Snapshot) {
        let mut sim = Sim::new(world(), 1, 20);
        let id = sim.add_rider_at(100.0, 0.0);
        let mut client = NetClient::new(&welcome(id));
        let snap = snapshot_of(&sim, id, 0);
        client.on_snapshot(snap.clone(), 0.0);
        (client, snap)
    }

    #[test]
    fn a_correction_is_gone_in_time_while_snapshots_keep_coming() {
        for (speed, back, within) in [
            (0.0, 3.0, EASE_MAX_MS),
            (0.0, 9.0, EASE_MAX_MS),
            (15.0, 9.0, EASE_MAX_MS),
            (15.0, 3.0, 450.0),
            (15.0, -3.0, EASE_MS),
        ] {
            let (mut client, mut snap) = steady();
            snap.you.s -= back;
            snap.you.speed = speed;
            let mut now = 0.0;
            let mut before = f64::MAX;
            while now <= 50.0 + within {
                snap.tick += 1;
                now += 50.0;
                client.on_snapshot(snap.clone(), now);
                let left = client.eased(now).0.abs();
                assert!(left <= before, "{speed} m/s, {back} m: grew");
                before = left;
            }
            assert!(before < 1e-6, "{speed} m/s, {back} m: {before} m left");
        }
    }

    #[test]
    fn a_freeze_leaves_the_clock_but_a_slower_line_moves_it() {
        for freeze in [400.0, 1000.0, 1500.0] {
            let (mut client, mut snap) = steady();
            let first = snap.tick;
            let sent = |s: &Snapshot| (s.tick - first) as f64 * 50.0;
            let before = client.clock_offset_ms.unwrap();
            // Everything sent during the freeze is handled at its end.
            for _ in 0..(freeze / 50.0) as u32 {
                snap.tick += 1;
                client.on_snapshot(snap.clone(), 50.0 + freeze);
            }
            for _ in 0..20 {
                snap.tick += 1;
                client.on_snapshot(snap.clone(), sent(&snap));
            }
            let moved = client.clock_offset_ms.unwrap() - before;
            assert!(moved.abs() < 60.0, "{freeze} ms: moved {moved} ms");
            // From now on all come 400 ms later.
            for _ in 0..12 {
                snap.tick += 1;
                client.on_snapshot(snap.clone(), sent(&snap) + 400.0);
            }
            let moved = client.clock_offset_ms.unwrap() - before;
            assert!((moved - 400.0).abs() < 1.0, "moved {moved} ms");
        }
    }

    /// `steady`, with snapshots telling how our inputs fare on the server.
    fn told(client: &mut NetClient, snap: &mut Snapshot, ack: u32, waiting: i8) {
        snap.tick += 1;
        snap.ack_seq = ack;
        snap.waiting = waiting;
        client.on_snapshot(snap.clone(), snap.tick as f64 * 50.0);
    }

    #[test]
    fn our_ticks_run_faster_while_inputs_come_late_and_slower_while_they_wait() {
        let (mut client, mut snap) = steady();
        client.step(Input::default(), 0.0);
        client.step(Input::default(), 0.0);
        assert_eq!(client.pace(), 1.0);
        told(&mut client, &mut snap, 1, -1);
        assert_eq!(client.pace(), 1.0 + PACE_STEP);
        // Enough are waiting: no faster, though one was late.
        told(&mut client, &mut snap, 1, PACE_WAITING_MOST);
        assert_eq!(client.pace(), 1.0);
        for _ in 0..PACE_SNAPSHOTS {
            told(&mut client, &mut snap, 1, 2);
        }
        assert_eq!(client.pace(), 1.0 - PACE_STEP);
        told(&mut client, &mut snap, 1, 1);
        assert_eq!(client.pace(), 1.0, "one may wait");
    }

    #[test]
    fn a_page_that_stood_still_goes_on_from_where_the_server_is() {
        let (mut client, mut snap) = steady();
        // Two inputs on their way all the time.
        client.step(Input::default(), 0.0);
        client.step(Input::default(), 0.0);
        for ack in 1..=100 {
            client.step(Input::default(), 0.0);
            told(&mut client, &mut snap, ack, 0);
        }
        assert!(!client.take_skipped());
        // It stops at input 102; the server uses those on their way, then
        // counts on without us.
        for ack in 101..=130 {
            told(&mut client, &mut snap, ack, if ack <= 102 { 0 } else { -1 });
        }
        assert!(client.take_skipped() && !client.take_skipped());
        let ClientMsg::Input { seq, .. } = client.step(Input::default(), 0.0) else {
            panic!("an input");
        };
        assert!((131..=133).contains(&seq), "{seq}");
        assert_eq!(client.pending.len(), 1);
    }

    #[test]
    fn delay_grows_with_jitter_within_its_limits() {
        assert_eq!(delay_for(0.0, 50.0), INTERPOLATION_DELAY_TICKS);
        assert_eq!(delay_for(25.0, 50.0), 3.0);
        assert_eq!(delay_for(500.0, 50.0), MAX_DELAY_TICKS);
    }

    #[test]
    fn a_steady_line_keeps_two_ticks() {
        let (mut sim, me, mut client, mut clock) = line_rider();
        ride_line(
            &mut client,
            &mut sim,
            &mut clock,
            me,
            200,
            |_| 30.0,
            |_, _| {},
        );
        assert!((client.delay_ticks(clock) - INTERPOLATION_DELAY_TICKS).abs() < 1e-9);
    }

    #[test]
    fn a_shaky_line_draws_others_further_back_and_a_steady_one_brings_them_closer() {
        let (mut sim, me, mut client, mut clock) = line_rider();
        let mut shown = Vec::new();
        ride_line(
            &mut client,
            &mut sim,
            &mut clock,
            me,
            400,
            shaky(120.0),
            |c, now| shown.push(c.delay_ticks(now)),
        );
        let shaken = *shown.last().unwrap();
        assert!(shaken > 3.0 && shaken < MAX_DELAY_TICKS, "{shaken}");
        // Very shaky: never more than the cap.
        ride_line(
            &mut client,
            &mut sim,
            &mut clock,
            me,
            400,
            shaky(240.0),
            |c, now| shown.push(c.delay_ticks(now)),
        );
        assert!(shown.iter().all(|&d| d <= MAX_DELAY_TICKS), "{shown:?}");
        ride_line(
            &mut client,
            &mut sim,
            &mut clock,
            me,
            600,
            |_| 30.0,
            |c, now| shown.push(c.delay_ticks(now)),
        );
        let calm = *shown.last().unwrap();
        assert!(calm < 2.1, "{calm}");
    }

    #[test]
    fn the_drawn_time_never_jumps_nor_goes_backwards() {
        // Whatever the line does, the drawn time runs at 0.9-1.1 × ours.
        let (mut sim, me, mut client, mut clock) = line_rider();
        let mut drawn = Vec::new();
        for late in [
            shaky(0.0),
            shaky(150.0),
            shaky(10.0),
            shaky(200.0),
            shaky(0.0),
        ] {
            ride_line(
                &mut client,
                &mut sim,
                &mut clock,
                me,
                300,
                late,
                |c, now| drawn.extend(c.render_tick(now).map(|t| (now, t * c.tick_ms()))),
            );
        }
        for pair in drawn.windows(2) {
            let [(a, ta), (b, tb)] = [pair[0], pair[1]];
            let rate = (tb - ta) / (b - a);
            assert!(
                (0.9 - 1e-9..=1.1 + 1e-9).contains(&rate),
                "{rate} at {a} ms"
            );
        }
    }

    #[test]
    fn a_late_snapshot_no_longer_leaves_others_without_one() {
        // Every snapshot 0-150 ms late. Drawn 2 ticks back, the drawn time
        // would often pass the newest snapshot (others pushed on from it and
        // snapped back when the late one comes); drawn further back, after
        // the first seconds, it never does.
        let (mut sim, me, mut client, mut clock) = line_rider();
        let (mut ran_out, mut ran_out_at_two) = (0, 0);
        ride_line(
            &mut client,
            &mut sim,
            &mut clock,
            me,
            600,
            shaky(150.0),
            |c, now| {
                let (Some(newest), Some(render)) = (c.snapshots.back(), c.render_tick(now)) else {
                    return;
                };
                let newest = newest.tick as f64;
                let at_two = render + c.delay_ticks(now) - INTERPOLATION_DELAY_TICKS;
                if now > 5000.0 {
                    ran_out += usize::from(render > newest);
                    ran_out_at_two += usize::from(at_two > newest);
                }
            },
        );
        assert_eq!(ran_out, 0);
        assert!(ran_out_at_two > 20, "{ran_out_at_two}");
    }

    #[test]
    fn stale_snapshots_are_ignored() {
        let sim = Sim::new(world(), 1, 20);
        let mut client = NetClient::new(&welcome(1));
        let mut sim = sim;
        let id = sim.add_rider_at(0.0, 0.0);
        let mut late = snapshot_of(&sim, id, 0);
        sim.tick = 10;
        client.on_snapshot(snapshot_of(&sim, id, 0), 0.0);
        late.events = vec![Event::Remounted { rider: id }];
        assert!(client.on_snapshot(late, 10.0).is_empty());
    }

    #[test]
    fn respawn_is_not_blended() {
        let a = RiderView::from(&Rider::new(1, 100.0, 0.0));
        let b = RiderView::from(&Rider::new(1, 900.0, 3.0));
        let v = lerp_view(&a, &b, 0.5);
        assert_eq!((v.s, v.x), (900.0, 3.0));
        // Normal moves blend, however far down the road.
        let far = 9_000_000.0;
        let c = RiderView::from(&Rider::new(1, far - 1.0, 0.0));
        let d = RiderView::from(&Rider::new(1, far + 1.0, 0.0));
        let v = lerp_view(&c, &d, 0.5);
        assert!((v.s - far).abs() < 1e-6, "{}", v.s);
    }

    #[test]
    fn sequence_numbers_wrap() {
        assert!(seq_is_after(5, 4));
        assert!(!seq_is_after(4, 4));
        assert!(seq_is_after(2, u32::MAX - 1));
        assert!(!seq_is_after(u32::MAX - 1, 2));
    }

    #[test]
    fn a_spectator_draws_the_followed_rider_first() {
        let mut sim = Sim::new(world(), 1, 20);
        for k in 0..3 {
            sim.add_rider_at(100.0 + k as f64 * 5.0, 0.0);
        }
        let mut client = NetClient::new(&Welcome {
            spectator: true,
            ..welcome(0)
        });
        client.world = sim.world.clone();
        for t in 0..6 {
            sim.step(&[Input::default(); 3]);
            // The server switches from rider 2 to rider 3 halfway.
            let target = if t < 3 { 2 } else { 3 };
            client.on_snapshot(snapshot_of(&sim, target, 0), t as f64 * 50.0);
            let view = client.view(t as f64 * 50.0, 0.0);
            assert_eq!(view[0].id, target, "tick {t}");
            assert_eq!(view.len(), 3, "everyone once");
            assert_eq!(client.nearby(), 2);
        }
        assert_eq!(client.me().id, 3);
    }
}
