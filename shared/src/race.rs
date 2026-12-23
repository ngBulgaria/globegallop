//! Races (M19): riders on a grid, a countdown, laps of the same road
//! ([`World::laps`]) to a finish line, places and times.
//!
//! A [`Race`] steps a [`Sim`] under race rules ([`Sim::racing`]) and keeps the
//! score beside it, so riding itself is the same code as in the endless game.
//! The lap line is [`RACE_LINE`] metres into every lap; positions keep
//! counting up, so the rider furthest along the road leads. A rider who
//! finished rides on by themselves for a moment, then leaves the road.
//! Offline the page runs it; online the server does.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::bot::Bot;
use crate::rider::Input;
use crate::sim::{Event, Sim};
use crate::tuning::*;
use crate::world::{CHUNK_LENGTH, World};

/// What the race's creator picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceRules {
    pub laps: u32,
    /// Lap length in road chunks of 3 km.
    pub lap_chunks: u32,
}

impl RaceRules {
    /// The nearest rules allowed: 1-10 laps of 3, 6, 9 or 12 km, at most
    /// 60 km in all (laps give way).
    pub fn new(laps: u32, lap_km: u32) -> Self {
        let lap_chunks = (lap_km as f64 * 1000.0 / CHUNK_LENGTH).round() as u32;
        let lap_chunks = lap_chunks.clamp(1, RACE_LAP_CHUNKS_MAX);
        let most = (RACE_DISTANCE_MAX / (lap_chunks as f64 * CHUNK_LENGTH)) as u32;
        Self {
            laps: laps.clamp(1, RACE_LAPS_MAX.min(most)),
            lap_chunks,
        }
    }

    /// Length of a lap, metres.
    pub fn lap_length(&self) -> f64 {
        self.lap_chunks as f64 * CHUNK_LENGTH
    }

    /// Where lap `lap` ends (0: the start line; the last one: the finish).
    pub fn line(&self, lap: u32) -> f64 {
        RACE_LINE + lap as f64 * self.lap_length()
    }
}

/// Where the rider in grid place `k` (0 = pole) starts.
pub fn grid_spot(k: usize) -> (f64, f32) {
    let lanes = RACE_GRID_LANES.len();
    let row = (k / lanes) as f64;
    (
        RACE_LINE - RACE_GRID_FRONT - row * RACE_GRID_ROW,
        RACE_GRID_LANES[k % lanes],
    )
}

/// Ticks on the grid before GO. A race's sim starts at tick 0, so riders
/// first move in the tick after this one.
pub fn countdown_ticks(tick_rate: u32) -> u32 {
    (RACE_COUNTDOWN * tick_rate.max(1) as f32).round() as u32
}

/// One rider's race.
#[derive(Debug, Clone)]
struct Entrant {
    id: u32,
    bot: bool,
    /// Road position when last seen racing.
    s: f64,
    laps: u32,
    /// When the lap they are on began, and their quickest one, seconds.
    lap_started: f64,
    best_lap: Option<f64>,
    lap_times: Vec<f64>,
    /// Their time, seconds from GO.
    finish: Option<f64>,
    /// Left the race without finishing.
    out: bool,
    unseats: u32,
}

/// One rider in the race's table, for the HUD and the results.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RaceLine {
    pub id: u32,
    pub bot: bool,
    /// Road position (for finished riders, where they finished).
    pub s: f64,
    /// Laps ridden.
    pub laps: u32,
    /// Their time from GO, seconds; `None` while riding (or, once the race
    /// is over, not finished).
    pub finish: Option<f32>,
    pub best_lap: Option<f32>,
    pub unseats: u32,
    /// Left the race without finishing.
    pub out: bool,
}

/// The race as everyone in it sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaceView {
    pub rules: RaceRules,
    /// Seconds to GO (0 once it runs).
    pub countdown: f32,
    /// Seconds since GO.
    pub time: f32,
    /// Seconds until whoever is still riding is placed as they are; `None`
    /// until a player finished (or the race has taken far too long).
    pub ends_in: Option<f32>,
    pub over: bool,
    /// Everyone who started, in race order.
    pub lines: Vec<RaceLine>,
}

#[derive(Debug, Clone)]
pub struct Race {
    rules: RaceRules,
    /// Ticks per second.
    rate: f64,
    /// Ticks to GO, then ticks since.
    countdown: u32,
    ticks: u32,
    entrants: Vec<Entrant>,
    /// Tick (since GO) at which the race ends because a player finished, and
    /// the one at which it ends whatever happens.
    ends_at: Option<u32>,
    limit: u32,
    over: bool,
    /// Riders who finished: who steers for them, and the tick they leave.
    finished: BTreeMap<u32, (Bot, u32)>,
    seed: u64,
    /// A featured race (M30 A): the AI horses are what it is about, so it
    /// goes on without players and the first finish of anyone starts the end.
    featured: bool,
}

impl Race {
    /// A new race on the track of `seed`: the `players` (their rider ids),
    /// then `bots`, all on the grid in that order (at most
    /// [`RACE_RIDERS_MAX`]; bots give way). Returns the sim to step it with,
    /// its riders in grid order.
    pub fn new(
        rules: RaceRules,
        seed: u64,
        tick_rate: u32,
        players: &[u32],
        bots: usize,
    ) -> (Self, Sim) {
        let players = &players[..players.len().min(RACE_RIDERS_MAX)];
        let riders = players.len() + bots.min(RACE_RIDERS_MAX - players.len());
        let mut sim = Sim::racing(World::laps(seed, rules.lap_chunks), seed, tick_rate);
        // Players first, so the bots' ids come after theirs.
        let entrants = (0..riders)
            .map(|k| {
                let (s, x) = grid_spot(k);
                let id = match players.get(k) {
                    Some(&id) => {
                        sim.add_rider_as(id, s, x);
                        id
                    }
                    None => sim.add_rider_at(s, x),
                };
                Entrant {
                    id,
                    bot: k >= players.len(),
                    s,
                    laps: 0,
                    lap_started: 0.0,
                    best_lap: None,
                    lap_times: Vec::new(),
                    finish: None,
                    out: false,
                    unseats: 0,
                }
            })
            .collect();
        let rate = tick_rate.max(1);
        let race = Self {
            rules,
            rate: rate as f64,
            countdown: countdown_ticks(rate),
            ticks: 0,
            entrants,
            ends_at: None,
            limit: (rules.line(rules.laps) / 1000.0 * RACE_LIMIT_PER_KM as f64 * rate as f64)
                as u32,
            over: false,
            finished: BTreeMap::new(),
            seed,
            featured: false,
        };
        (race, sim)
    }

    /// Makes this a featured race (M30 A): it ends [`RACE_END_AFTER`] after
    /// the first finish, a bot's too, or [`FEATURED_LIMIT_S`] after GO, and
    /// players leaving don't end it.
    pub fn featured(mut self) -> Self {
        self.featured = true;
        self.limit = self.limit.min((FEATURED_LIMIT_S as f64 * self.rate) as u32);
        self
    }

    /// Is this a featured race?
    pub fn is_featured(&self) -> bool {
        self.featured
    }

    /// Still on the grid, waiting for GO.
    pub fn waiting(&self) -> bool {
        self.countdown > 0
    }

    /// Everyone finished, or the time ran out.
    pub fn over(&self) -> bool {
        self.over
    }

    /// Has this rider finished?
    pub fn has_finished(&self, id: u32) -> bool {
        self.entrants
            .iter()
            .any(|e| e.id == id && e.finish.is_some())
    }

    /// The time of each lap a rider finished, seconds.
    pub fn lap_times(&self, id: u32) -> &[f64] {
        let entrant = self.entrants.iter().find(|e| e.id == id);
        entrant.map_or(&[], |e| &e.lap_times)
    }

    /// A rider leaves the race (and the road, unless nobody else is on it).
    /// Finished, they keep their place; else they are placed where they
    /// were, as not finished.
    pub fn retire(&mut self, sim: &mut Sim, id: u32) {
        if let Some(e) = self.entrants.iter_mut().find(|e| e.id == id)
            && e.finish.is_none()
        {
            e.out = true;
        }
        if sim.riders.len() > 1 {
            sim.remove_rider(id);
        }
        // With no player left to finish, the bots needn't either (but an
        // featured race is the bots' own).
        let mut players = self.entrants.iter().filter(|e| !e.bot).peekable();
        if !self.featured && players.peek().is_some() && players.all(|e| e.out) {
            self.over = true;
        }
    }

    /// Ends the race now: whoever is still riding is placed as they are.
    pub fn stop(&mut self) {
        self.over = true;
    }

    /// One tick: nobody moves before GO, then [`Sim::step_claimed`], laps and
    /// finishes. Inputs of riders who finished are replaced.
    pub fn step(&mut self, sim: &mut Sim, inputs: &[Input], claims: &[Option<u32>]) -> Vec<Event> {
        if self.countdown > 0 {
            self.countdown -= 1;
            sim.wait();
            return Vec::new();
        }
        let mut inputs = inputs.to_vec();
        for (i, input) in inputs.iter_mut().enumerate() {
            if let Some((bot, _)) = self.finished.get_mut(&sim.riders[i].id) {
                *input = bot.think(sim, i);
                // Riding on, not fighting (the road past the line is clear,
                // so there is nothing to jump).
                input.buttons &= Input::BRAKE;
            }
        }
        let before: Vec<f64> = sim.riders.iter().map(|r| r.s).collect();
        let events = sim.step_claimed(&inputs, claims);
        self.ticks += 1;
        if !self.over {
            self.cross_lines(sim, &before);
            let all = |e: &Entrant| e.finish.is_some() || e.out;
            self.over = self.entrants.iter().all(all) || self.ticks >= self.end();
        }
        // Riders who finished leave the road (one stays, so there is
        // always someone to look at).
        let ticks = self.ticks;
        for (&id, _) in self.finished.iter().filter(|(_, (_, t))| ticks >= *t) {
            if sim.riders.len() > 1 {
                sim.remove_rider(id);
            }
        }
        events
    }

    /// The tick (since GO) at which the race ends if it isn't over before.
    fn end(&self) -> u32 {
        self.ends_at.unwrap_or(self.limit).min(self.limit)
    }

    /// Riders in the saddle who passed the end of their lap this tick
    /// finish it, at the moment within the tick they crossed.
    fn cross_lines(&mut self, sim: &Sim, before: &[f64]) {
        for (r, &was) in sim.riders.iter().zip(before) {
            let Some(e) = self.entrants.iter_mut().find(|e| e.id == r.id) else {
                continue;
            };
            if e.finish.is_some() || e.out {
                continue;
            }
            e.s = r.s;
            e.unseats = r.unseats;
            let line = self.rules.line(e.laps + 1);
            if r.s < line || !r.is_mounted() {
                continue;
            }
            let part = if was < line {
                (line - was) / (r.s - was)
            } else {
                0.0
            };
            let now = (self.ticks as f64 - 1.0 + part) / self.rate;
            let lap = now - e.lap_started;
            e.best_lap = Some(e.best_lap.map_or(lap, |b| b.min(lap)));
            e.lap_times.push(lap);
            e.lap_started = now;
            e.laps += 1;
            if e.laps < self.rules.laps {
                continue;
            }
            e.finish = Some(now);
            e.s = line;
            let bot = Bot::new(self.seed ^ ((r.id as u64) << 32));
            let leaves = self.ticks + (RACE_ROLL_OUT as f64 * self.rate) as u32;
            self.finished.insert(r.id, (bot, leaves));
            if (!e.bot || self.featured) && self.ends_at.is_none() {
                self.ends_at = Some(self.ticks + (RACE_END_AFTER as f64 * self.rate) as u32);
            }
        }
    }

    /// Where everyone stands: finished riders by time, then the others by
    /// road position (ties: grid order).
    pub fn view(&self) -> RaceView {
        let mut order: Vec<&Entrant> = self.entrants.iter().collect();
        order.sort_by(|a, b| match (a.finish, b.finish) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.s.total_cmp(&a.s),
        });
        let seconds = |ticks: u32| (ticks as f64 / self.rate) as f32;
        let left = seconds(self.end().saturating_sub(self.ticks));
        RaceView {
            rules: self.rules,
            countdown: seconds(self.countdown),
            time: seconds(self.ticks),
            ends_in: (!self.over && (self.ends_at.is_some() || left <= RACE_END_AFTER))
                .then_some(left),
            over: self.over,
            lines: order
                .into_iter()
                .map(|e| RaceLine {
                    id: e.id,
                    bot: e.bot,
                    s: e.s,
                    laps: e.laps,
                    finish: e.finish.map(|t| t as f32),
                    best_lap: e.best_lap.map(|t| t as f32),
                    unseats: e.unseats,
                    out: e.out,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::in_kick_reach;
    use crate::world::signed_delta;

    const RATE: u32 = 20;

    /// A race with every rider steered by a bot (players too).
    struct Ride {
        race: Race,
        sim: Sim,
        bots: BTreeMap<u32, Bot>,
    }

    impl Ride {
        fn new(rules: RaceRules, seed: u64, players: usize, bots: usize) -> Self {
            let players: Vec<u32> = (1..=players as u32).collect();
            let (race, sim) = Race::new(rules, seed, RATE, &players, bots);
            let bots = sim
                .riders
                .iter()
                .map(|r| (r.id, Bot::new(seed * 100 + r.id as u64)))
                .collect();
            Self { race, sim, bots }
        }

        fn tick(&mut self) -> Vec<Event> {
            let inputs: Vec<Input> = (0..self.sim.riders.len())
                .map(|i| {
                    let id = self.sim.riders[i].id;
                    self.bots.get_mut(&id).unwrap().think(&self.sim, i)
                })
                .collect();
            self.race.step(&mut self.sim, &inputs, &[])
        }

        fn secs(&mut self, secs: f32) {
            for _ in 0..(secs * RATE as f32).round() as u32 {
                self.tick();
            }
        }

        /// Puts a rider just before the line ending their last lap.
        fn near_finish(&mut self, id: u32, metres: f64, speed: f32) {
            let laps = self.race.rules.laps;
            let s = self.race.rules.line(laps) - metres;
            let e = self.race.entrants.iter_mut().find(|e| e.id == id).unwrap();
            e.laps = laps - 1;
            let i = self.sim.index_of(id).unwrap();
            let x = self.sim.riders[i].x;
            self.sim.riders[i].respawn(s, x);
            self.sim.riders[i].set_pace(speed);
        }
    }

    #[test]
    fn rules_stay_within_bounds() {
        let r = RaceRules::new(3, 3);
        assert_eq!((r.laps, r.lap_length()), (3, 3000.0));
        assert_eq!((r.line(0), r.line(3)), (40.0, 9040.0));
        assert_eq!(RaceRules::new(0, 0), RaceRules::new(1, 3));
        assert_eq!(RaceRules::new(99, 99), RaceRules::new(5, 12));
        assert_eq!(RaceRules::new(10, 6).laps, 10);
        assert_eq!(RaceRules::new(10, 9).laps, 6);
    }

    #[test]
    fn the_grid_is_behind_the_line_on_clear_road_and_out_of_kicking_reach() {
        for seed in 0..50 {
            let (_, sim) = Race::new(RaceRules::new(2, 3), seed, RATE, &[1, 2, 3, 4], 99);
            assert_eq!(sim.riders.len(), RACE_RIDERS_MAX);
            assert!(sim.world.obstacles_near(0.0, 150.0).is_empty());
            assert!(sim.world.bridges_near(0.0, 150.0).is_empty());
            for (i, a) in sim.riders.iter().enumerate() {
                assert!(a.s > 0.0 && a.s < RACE_LINE);
                for b in &sim.riders[i + 1..] {
                    let (ds, dx) = (signed_delta(a.s, b.s), b.x - a.x);
                    assert!(!in_kick_reach(ds, dx, dx.signum(), false));
                    assert!(ds.abs() > 3.0 || dx.abs() > 1.5, "on top of each other");
                }
            }
        }
    }

    #[test]
    fn nobody_moves_before_go() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 3, 1, 5);
        let start = ride.sim.riders.clone();
        assert!(ride.race.waiting());
        assert_eq!(ride.race.view().countdown, RACE_COUNTDOWN);
        ride.secs(RACE_COUNTDOWN);
        assert_eq!(ride.sim.riders, start);
        assert!(!ride.race.waiting());
        assert_eq!(ride.race.view().time, 0.0);
        ride.tick();
        assert!(ride.sim.riders.iter().all(|r| r.speed > 0.0));
    }

    #[test]
    fn bots_finish_every_race() {
        for seed in 1..=4 {
            let rules = RaceRules::new(2, 3);
            let mut ride = Ride::new(rules, seed, 0, 8);
            let mut secs = 0;
            while !ride.race.over() {
                ride.secs(1.0);
                secs += 1;
                assert!(secs < 600, "seed {seed}: {:?}", ride.race.view());
            }
            let view = ride.race.view();
            assert_eq!(view.lines.len(), 8);
            for pair in view.lines.windows(2) {
                assert!(pair[0].finish.unwrap() <= pair[1].finish.unwrap());
            }
            for l in &view.lines {
                assert_eq!(l.laps, 2);
                let (time, best) = (l.finish.unwrap(), l.best_lap.unwrap());
                assert!(best <= time / 2.0 + 0.01 && best > 60.0, "{l:?}");
            }
            // 6 km at about 25 m/s.
            assert!((200.0..450.0).contains(&view.lines[0].finish.unwrap()));
        }
    }

    #[test]
    fn times_are_worked_out_within_the_tick_and_order_the_places() {
        let mut ride = Ride::new(RaceRules::new(3, 3), 5, 2, 0);
        ride.secs(RACE_COUNTDOWN);
        let (a, b) = (ride.sim.riders[0].id, ride.sim.riders[1].id);
        // Both cross in the same tick, b 10 cm ahead.
        ride.near_finish(a, 0.6, GALLOP_SPEED);
        ride.near_finish(b, 0.5, GALLOP_SPEED);
        ride.tick();
        let view = ride.race.view();
        let ids: Vec<u32> = view.lines.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![b, a]);
        let t = |k: usize| view.lines[k].finish.unwrap();
        assert!((t(1) - t(0) - 0.1 / GALLOP_SPEED).abs() < 1e-3);
        assert!(t(0) > 0.0 && t(1) < 0.05);
        assert!(view.over);
    }

    #[test]
    fn riders_on_foot_finish_only_back_in_the_saddle() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 5, 1, 1);
        ride.secs(RACE_COUNTDOWN);
        let id = ride.sim.riders[0].id;
        ride.near_finish(id, 2.0, GALLOP_SPEED);
        ride.sim.riders[0].knock_off();
        ride.secs(0.5);
        assert!(ride.sim.riders[0].s > ride.race.rules.line(1));
        assert!(!ride.race.has_finished(id));
        ride.secs(8.0);
        assert!(ride.race.has_finished(id));
    }

    #[test]
    fn a_finished_rider_rides_on_then_leaves_and_never_fights() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 5, 1, 1);
        ride.secs(RACE_COUNTDOWN);
        let id = ride.sim.riders[0].id;
        ride.near_finish(id, 1.0, GALLOP_SPEED);
        ride.tick();
        assert!(ride.race.has_finished(id));
        ride.secs(RACE_ROLL_OUT - 0.5);
        assert!(ride.sim.rider(id).is_some());
        let at = ride.sim.rider(id).unwrap().s;
        assert!(at > ride.race.rules.line(1) + 50.0);
        ride.secs(0.6);
        assert!(ride.sim.rider(id).is_none());
        // Still first in the table, at the line.
        let first = ride.race.view().lines[0];
        assert_eq!((first.id, first.s), (id, ride.race.rules.line(1)));
    }

    #[test]
    fn a_featured_race_ends_a_minute_after_anyone_finishes_and_goes_on_without_players() {
        let mut ride = Ride::new(RaceRules::new(2, 3), 5, 1, 2);
        ride.race = ride.race.featured();
        assert!(ride.race.is_featured());
        ride.secs(RACE_COUNTDOWN);
        let ids: Vec<u32> = ride.sim.riders.iter().map(|r| r.id).collect();
        // The only player leaves: the AI horses race on.
        ride.race.retire(&mut ride.sim, ids[0]);
        ride.secs(1.0);
        assert!(!ride.race.over());
        // A bot's finish starts the last minute.
        ride.near_finish(ids[1], 1.0, GALLOP_SPEED);
        ride.secs(1.0);
        let ends_in = ride.race.view().ends_in.unwrap();
        assert!((58.9..60.0).contains(&ends_in), "{ends_in}");
        ride.secs(60.0);
        assert!(ride.race.over());
        // And it never runs past its limit, however long the track.
        let long = Ride::new(RaceRules::new(10, 12), 5, 0, 2).race.featured();
        assert_eq!(long.end(), (FEATURED_LIMIT_S * RATE as f32) as u32);
    }

    #[test]
    fn the_race_ends_a_minute_after_the_first_player_not_the_first_bot() {
        let mut ride = Ride::new(RaceRules::new(2, 3), 5, 2, 1);
        ride.secs(RACE_COUNTDOWN);
        let ids: Vec<u32> = ride.sim.riders.iter().map(|r| r.id).collect();
        ride.near_finish(ids[2], 1.0, GALLOP_SPEED); // the bot
        ride.secs(1.0);
        assert!(ride.race.has_finished(ids[2]));
        assert_eq!(ride.race.view().ends_in, None);
        ride.near_finish(ids[0], 1.0, GALLOP_SPEED);
        ride.secs(1.0);
        let ends_in = ride.race.view().ends_in.unwrap();
        assert!((58.9..60.0).contains(&ends_in), "{ends_in}");
        ride.secs(58.0);
        assert!(!ride.race.over());
        ride.secs(2.0);
        let view = ride.race.view();
        assert!(view.over);
        let order: Vec<u32> = view.lines.iter().map(|l| l.id).collect();
        assert_eq!(order, vec![ids[2], ids[0], ids[1]]);
        assert_eq!(view.lines[2].finish, None);
        // Crossing the line afterwards changes nothing.
        ride.near_finish(ids[1], 1.0, GALLOP_SPEED);
        ride.secs(1.0);
        assert_eq!(ride.race.view().lines[2].finish, None);
    }

    #[test]
    fn harder_bots_finish_sooner() {
        use crate::bot::BotLevel;
        // The winners' times over many tracks together: one race varies by
        // as much as the levels differ (about 10 s over 6 km), so a few
        // say nothing.
        let won_in = |seed: u64, level| -> f32 {
            let mut ride = Ride::new(RaceRules::new(1, 3), seed, 0, 5);
            for (id, bot) in &mut ride.bots {
                *bot = Bot::of_level(seed * 100 + *id as u64, level);
            }
            while ride.race.view().lines[0].finish.is_none() {
                ride.tick();
            }
            ride.race.view().lines[0].finish.unwrap()
        };
        let time = |level| -> f32 {
            std::thread::scope(|scope| {
                let won_in = &won_in;
                let some: Vec<_> = (0..4)
                    .map(|k| {
                        scope.spawn(move || {
                            (0..8).map(|n| won_in(1 + k + n * 4, level)).sum::<f32>()
                        })
                    })
                    .collect();
                some.into_iter().map(|t| t.join().unwrap()).sum()
            })
        };
        let (easy, hard) = (time(BotLevel::Easy), time(BotLevel::Hard));
        assert!(easy > hard + 32.0 * 2.0, "easy {easy}, hard {hard}");
    }

    #[test]
    fn players_keep_their_ids_and_bots_get_others() {
        let (race, sim) = Race::new(RaceRules::new(1, 3), 5, RATE, &[41, 7], 2);
        let ids: Vec<u32> = sim.riders.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![41, 7, 42, 43]);
        let bots: Vec<bool> = race.view().lines.iter().map(|l| l.bot).collect();
        assert_eq!(bots, vec![false, false, true, true]);
    }

    #[test]
    fn a_rider_who_leaves_is_placed_where_they_were() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 5, 2, 1);
        ride.secs(RACE_COUNTDOWN + 5.0);
        ride.race.retire(&mut ride.sim, 1);
        assert!(ride.sim.rider(1).is_none() && !ride.race.over());
        let line = |r: &Race| *r.view().lines.iter().find(|l| l.id == 1).unwrap();
        let left_at = line(&ride.race);
        assert!(left_at.out && left_at.finish.is_none() && left_at.s > RACE_LINE);
        ride.secs(2.0);
        assert_eq!(line(&ride.race), left_at);
        assert_eq!(ride.race.view().lines[2].id, 1, "behind those still riding");
        // The last player gives up: no need to wait for the bot.
        ride.race.retire(&mut ride.sim, 2);
        assert!(ride.race.over());
    }

    #[test]
    fn leaving_after_the_finish_keeps_the_place() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 5, 2, 0);
        ride.secs(RACE_COUNTDOWN);
        ride.near_finish(1, 1.0, GALLOP_SPEED);
        ride.tick();
        ride.race.retire(&mut ride.sim, 1);
        let first = ride.race.view().lines[0];
        assert!(first.id == 1 && first.finish.is_some() && !first.out);
        assert!(!ride.race.over(), "the other still rides");
        ride.race.retire(&mut ride.sim, 2);
        ride.tick();
        assert!(ride.race.over());
    }

    #[test]
    fn a_race_nobody_finishes_ends_all_the_same() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 5, 1, 0);
        ride.secs(RACE_COUNTDOWN);
        let limit = ride.race.limit;
        assert_eq!(limit, (3.04 * 180.0 * RATE as f32) as u32);
        ride.race.ticks = limit - 30 * RATE;
        assert_eq!(ride.race.view().ends_in, Some(30.0));
        ride.secs(29.0);
        assert!(!ride.race.over());
        ride.secs(1.0);
        assert!(ride.race.over());
    }

    #[test]
    fn a_fresh_horse_comes_where_you_fell() {
        let mut ride = Ride::new(RaceRules::new(1, 3), 5, 1, 3);
        ride.secs(RACE_COUNTDOWN + 4.0);
        ride.sim.riders[0].fall_in_river(); // no horse to run back to
        let fell_at = ride.sim.riders[0].s;
        for _ in 0..200 {
            ride.tick();
            if ride.sim.riders[0].is_mounted() {
                break;
            }
        }
        assert!(ride.sim.riders[0].is_mounted());
        let moved = signed_delta(fell_at, ride.sim.riders[0].s);
        assert!((-50.0..1.0).contains(&moved), "{moved}");
    }

    #[test]
    fn the_pull_is_half_the_endless_one() {
        let world = || World::laps(1, 1);
        let mut race = Sim::racing(world(), 1, RATE);
        let mut endless = Sim::new(world(), 1, RATE);
        for sim in [&mut race, &mut endless] {
            sim.add_rider_at(100.0, 0.0);
            sim.add_rider_at(400.0, 0.0);
        }
        assert_eq!(race.pull(0), 1.0 + RACE_PULL_MAX);
        assert_eq!(endless.pull(0), 1.0 + PULL_MAX);
        assert_eq!(race.pull(1), 1.0);
    }
}
