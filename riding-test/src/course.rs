//! A short road made for one drill, and the horse riding it: the game's own
//! race and rules, only the road and the other riders are arranged.

use std::collections::BTreeMap;

use gallop_shared::DEFAULT_TICK_RATE;
use gallop_shared::coded::Coded;
use gallop_shared::hazards::{HazardKind, Hazards};
use gallop_shared::race::RaceRules;
use gallop_shared::ride::{Bots, Ride};
use gallop_shared::rider::{Input, Rider};
use gallop_shared::rng::Rng;
use gallop_shared::sim::{Event, UnseatHow};
use gallop_shared::world::{MAX_TURN, MIN_RADIUS, SEGMENT_LENGTH, Segment, World, plateau};

use crate::{Failure, Subject};

/// The race the drills are pieces of: 60 km, so there is an early and a late.
const LAPS: (u32, u32) = (5, 12);
/// Road made beyond the start of a drill, metres.
const ROAD_AHEAD: f64 = 2900.0;

/// Where in the race a drill is ridden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    /// In the first half, or in the last twentieth.
    Any,
    /// In the last twentieth: a horse may save itself up to then.
    Late,
}

/// The road of a drill, straight, flat and empty to begin with.
pub struct Road {
    /// Where the horse starts, metres from the start line.
    pub start: f64,
    segments: Vec<Segment>,
    pub world: Option<World>,
}

impl Road {
    pub fn new(rng: &mut Rng, when: When) -> Self {
        let rules = RaceRules::new(LAPS.0, LAPS.1);
        let part = if when == When::Late || rng.chance(0.5) {
            0.951
        } else {
            rng.range(0.02, 0.5)
        };
        let step = SEGMENT_LENGTH as f64;
        let start = (rules.line(rules.laps) * part as f64 / step).round() * step;
        let straight = Segment {
            curve: 0.0,
            height: 0.0,
        };
        Self {
            start,
            segments: vec![straight; ((start + ROAD_AHEAD) / step) as usize],
            world: None,
        }
    }

    /// Hard bends from 50 m on, one after another: the tight end of what the
    /// game makes (up to 150 m of radius), each turning as far as one may.
    pub fn bends(mut self, rng: &mut Rng) -> Self {
        let mut at = (self.start / SEGMENT_LENGTH as f64) as usize + 10;
        while at < self.segments.len() {
            let radius = rng.range(MIN_RADIUS, 150.0);
            let side = if rng.chance(0.5) { -1.0 } else { 1.0 };
            let turn = rng.range(0.6, 1.0) * MAX_TURN;
            // Eased in and out: full for about 3/4 of it.
            let long = (turn * radius / (0.75 * SEGMENT_LENGTH)) as usize;
            for (k, segment) in self.segments[at..].iter_mut().take(long).enumerate() {
                segment.curve = side / radius * plateau((k as f32 + 0.5) / long as f32);
            }
            at += long + rng.range_usize(0, 12);
        }
        self
    }

    /// The road done, to put things on.
    pub fn world(&self) -> World {
        World::from_segments(self.segments.clone())
    }

    pub fn with(mut self, world: World) -> Self {
        self.world = Some(world);
        self
    }

    pub fn with_hazards(self, hazards: Hazards) -> Self {
        let world = self.world().with_hazards(hazards);
        self.with(world)
    }

    /// Metres from the start line of a place `ahead` of the drill's start.
    pub fn at(&self, ahead: f32) -> f64 {
        self.start + ahead as f64
    }
}

/// A drill being ridden.
pub struct Course {
    pub ride: Ride,
    coded: Coded,
    start: f64,
    /// Ticks since it began.
    ticks: u32,
    /// What happened in the last tick.
    pub events: Vec<Event>,
    crashed: Option<String>,
    /// How it rode just before the last tick, for the report.
    before: String,
}

impl Course {
    /// `subject` in the first saddle, galloping in the middle of the road
    /// but for `x`; `others` more riders after it (their ids 2, 3, …),
    /// standing far behind until they are put somewhere.
    pub fn new(subject: &Subject, road: &Road, x: f32, others: usize, seed: u32) -> Self {
        let rules = RaceRules::new(LAPS.0, LAPS.1);
        let horses = Bots::Horses(vec![subject.horse.clone(); 1 + others]);
        let mut ride = Ride::new(rules, seed, DEFAULT_TICK_RATE, &[], &horses);
        ride.sim.world = road.world.clone().unwrap_or_else(|| road.world());
        let coded = Coded::new(seed, &ride.sim, subject.code.map(|code| (1, code)));
        let me = &mut ride.sim.riders[0];
        me.teleport(road.start, x);
        me.speed = gallop_shared::tuning::GALLOP_SPEED;
        let mut course = Self {
            ride,
            coded,
            start: road.start,
            ticks: 0,
            events: Vec::new(),
            crashed: None,
            before: String::new(),
        };
        while course.ride.race.waiting() {
            course.tick();
        }
        course.ticks = 0;
        course
    }

    pub fn me(&self) -> &Rider {
        &self.ride.sim.riders[0]
    }

    pub fn rider(&mut self, k: usize) -> &mut Rider {
        &mut self.ride.sim.riders[k]
    }

    /// Metres ridden and seconds passed.
    pub fn metres(&self) -> f32 {
        (self.me().s - self.start) as f32
    }

    pub fn seconds(&self) -> f32 {
        self.ticks as f32 * self.ride.sim.dt
    }

    /// Puts rider `k` in the saddle at `s`, `x` with this speed, to be
    /// repeated every tick: it rides as it is told, whatever happens.
    pub fn place(&mut self, k: usize, s: f64, x: f32, speed: f32) {
        let r = self.rider(k);
        r.teleport(s.max(0.0), x);
        r.speed = speed;
    }

    /// One tick; the others press nothing.
    pub fn tick(&mut self) {
        self.before = format!("at x {:.1}, {:.0} m/s", self.me().x, self.me().speed);
        let (answers, crashes) = self.coded.answers(&self.ride);
        if let Some(crash) = crashes.into_iter().next() {
            self.crashed = Some(crash.why);
        }
        let others: BTreeMap<u32, Input> = (self.ride.sim.riders.iter().skip(1))
            .map(|r| (r.id, Input::default()))
            .collect();
        self.events =
            (self.ride).step(|r| Some((*answers.get(&r.id).or_else(|| others.get(&r.id))?, None)));
        self.ticks += 1;
    }

    /// Did this happen to (or by) our horse in the last tick?
    pub fn happened(&self, what: impl Fn(&Event) -> bool) -> bool {
        self.events.iter().any(|e| e.involves(1) && what(e))
    }

    pub fn fail(&self, what: impl Into<String>) -> Failure {
        Failure {
            track: 0,
            at: Some((self.metres(), self.seconds())),
            what: what.into(),
        }
    }

    /// What went wrong in the last tick, as every drill sees it: a crash of
    /// the code, a fall, a stumble, off the road.
    pub fn trouble(&self) -> Option<String> {
        if let Some(why) = &self.crashed {
            return Some(format!("its code crashed: {why}"));
        }
        let me = self.me();
        let at = &self.before;
        for e in &self.events {
            let what = match *e {
                Event::FellOffRoad { rider: 1 } => "thrown off beside the road".to_string(),
                Event::FellInGap { rider: 1 } => "fell into the bridge's hole".to_string(),
                Event::HitRock { rider: 1, thrown } => hit("a rock", thrown),
                Event::HazardHit {
                    rider: 1,
                    hazard,
                    thrown,
                } => match hazard {
                    HazardKind::Tree => hit("a falling or fallen tree", thrown),
                    HazardKind::Rockfall => hit("a boulder", thrown),
                    HazardKind::Stampede => hit("cattle", thrown),
                },
                Event::Slipped { rider: 1 } => "slipped in mud, too fast".to_string(),
                Event::Stumbled { rider: 1, .. } => "stumbled over a vine".to_string(),
                Event::CliffLanding {
                    rider: 1,
                    good: false,
                } => "a bad landing (steering as it came down)".to_string(),
                Event::Unseat { victim: 1, how, .. } => match how {
                    UnseatHow::Kick => "kicked off".to_string(),
                    UnseatHow::Landing => "landed on".to_string(),
                    UnseatHow::Lasso => "pulled off by a lasso".to_string(),
                },
                _ => continue,
            };
            return Some(format!("{what} {at}"));
        }
        (me.is_mounted() && !me.airborne && !me.on_road()).then(|| format!("left the road {at}"))
    }

    /// Rides `metres` within `limit` seconds. `each` runs before every tick
    /// (to move the others) and after it says whether something is wrong
    /// beyond the usual ([`Course::trouble`]).
    pub fn through(
        &mut self,
        metres: f32,
        limit: f32,
        mut each: impl FnMut(&mut Self) -> Option<String>,
    ) -> Result<(), Failure> {
        while self.metres() < metres {
            self.tick();
            if let Some(what) = each(self).or_else(|| self.trouble()) {
                return Err(self.fail(what));
            }
            if self.seconds() > limit {
                return Err(self.fail(format!("too slow: {metres:.0} m take at most {limit:.0} s")));
            }
        }
        Ok(())
    }
}

fn hit(what: &str, thrown: bool) -> String {
    let how = if thrown {
        "thrown off by"
    } else {
        "stumbled over"
    };
    format!("{how} {what}")
}
