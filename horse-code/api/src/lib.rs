//! What the code of a featured race's horse is given and what it answers.
//!
//! A horse's code is `horses/NN-name/ride.rs` with one function:
//!
//! ```ignore
//! use gallop_horse_api::*;
//!
//! pub fn ride(view: &View, memory: &mut Memory) -> Answer {
//!     Answer { steer: -view.me.x * 0.3, ..Answer::default() }
//! }
//! ```
//!
//! It is called once a tick ([`View::dt`] seconds, 20 a second) from GO to
//! the finish. The same [`View`] and [`Memory`] must always give the same
//! answer; for chance there are the [`View::dice`].
//!
//! **Measures.** Metres, seconds and metres a second. *Ahead* is along the
//! road from the middle of our horse (negative: behind us), *x* is sideways
//! from the middle of the road (negative: left). The road is `-7..7`, with a
//! rumble strip to 7.9; beyond 8.9 at speed we are thrown.
//!
//! **Reaction time.** Our own horse and the road are as they are now. Other
//! riders, hazards and orbs are news that comes [`REACTION`] seconds late:
//! they are where they would be by now had they gone on as they did then.
//!
//! **What isn't allowed** (the build refuses it): `loop`, `while`, ranges
//! that don't end in a number up to 100 (but in `list[a..b]`,
//! `(a..b).contains(…)` and patterns they may), functions that call
//! themselves, implementing Rust's traits other than `Default`, statics,
//! macros other than `matches!`, attributes, and anything outside this crate
//! and `core`. A crash (such as an index out of
//! range) hands the horse to its prebuilt strategy for the rest of the race.

#![no_std]
#![forbid(unsafe_code)]

use core::ops::{Deref, DerefMut};

mod rules;

pub use rules::*;

/// A horse's code.
pub type Code = fn(&View, &mut Memory) -> Answer;

/// What a horse remembers from tick to tick; all 0 at the start of a race.
pub type Memory = [f32; 64];

/// What the horse does this tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Answer {
    /// -1 (full left) to 1 (full right). On foot: dodging sideways.
    pub steer: f32,
    /// Kicks the rider beside us (see [`Me::can_kick`]).
    pub kick: bool,
    pub jump: bool,
    /// Casts the spell held.
    pub cast: bool,
    /// One pump of the brake: takes [`BRAKE_STEP`] off full speed, held for
    /// [`BRAKE_HOLD`] seconds, then it slowly comes back.
    pub brake: bool,
}

/// Everything a horse sees in one tick.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// Seconds in a tick.
    pub dt: f32,
    /// Four new random numbers from 0 to 1.
    pub dice: [f32; 4],
    pub me: Me,
    pub road: Road,
    /// The other riders up to [`SIGHT`] ahead and behind, in road order (the
    /// last one is the furthest ahead).
    pub riders: List<Other, 16>,
    /// Trees, boulders, cattle, vines and lassos from 20 m behind us to
    /// [`SIGHT`] ahead.
    pub hazards: List<Hazard, 48>,
    /// The orbs there to be picked up, ahead of us: each holds a spell.
    pub orbs: List<Orb, 16>,
    pub race: Race,
}

/// Our own horse and rider.
#[derive(Debug, Clone, PartialEq)]
pub struct Me {
    pub x: f32,
    pub speed: f32,
    /// How fast we move sideways (positive: right).
    pub side_speed: f32,
    /// Where we would settle sideways if we stopped steering now.
    pub settles_at: f32,
    /// Off the horse: we run back to it by ourselves.
    pub on_foot: bool,
    /// In the air: jumping, or flying off a cliff or a ramp ([`Me::flying`]).
    /// Little steering there, and none of the bend's push.
    pub airborne: bool,
    pub flying: bool,
    /// A kick, a jump pressed now would start.
    pub can_kick: bool,
    pub can_jump: bool,
    /// The share of full speed held back by the brake, 0 to 1.
    pub brake: f32,
    /// Seconds since the brake was last pumped (at most [`BRAKE_HOLD`]).
    pub since_brake: f32,
    /// The spell held.
    pub held: Option<Spell>,
    /// Seconds left of the shield, the wind, stumbling, a boost, a slingshot.
    pub shield: f32,
    pub wind: f32,
    pub stumble: f32,
    pub boost: f32,
    pub slingshot: f32,
    /// The next kick is a Thunder Kick.
    pub thunder: bool,
    /// How strongly the horse ahead tows us, 0 to 1.
    pub wake: f32,
    /// The charge from being towed, 0 to 1. Leaving the wake with at least
    /// [`SLINGSHOT_MIN_TOW`] slings us forward.
    pub tow: f32,
}

/// The road up to [`SIGHT`] ahead, as it always is.
#[derive(Debug, Clone, PartialEq)]
pub struct Road {
    /// How hard the road bends (positive: to the right) every 5 m, the first one
    /// [`Road::bends_from`] ahead. See [`Road::bend_at`].
    pub bends: [f32; BENDS],
    /// Where the first bend is: 0 to 5 m behind us.
    pub bends_from: f32,
    /// Where it rains: bends push harder and steering grips less.
    pub rain: List<Stretch, 4>,
    /// Rocks, mud, speed pads and ramps.
    pub things: List<Thing, 48>,
    pub cliffs: List<Cliff, 8>,
    /// Broken bridges: a hole, with a narrow beam across.
    pub bridges: List<Bridge, 4>,
    /// Where trees and boulders can come down, and cattle graze.
    pub sites: List<Site, 16>,
}

/// How many [`Road::bends`] there are.
pub const BENDS: usize = 42;

impl Road {
    /// How hard the road bends `ahead` metres from here (0: straight, 0.01: a
    /// bend of 100 m radius, positive: to the right).
    pub fn bend_at(&self, ahead: f32) -> f32 {
        let at = ((ahead - self.bends_from) / 5.0).clamp(0.0, (BENDS - 1) as f32);
        let k = (at as usize).min(BENDS - 2);
        let (a, b) = (self.bends[k], self.bends[k + 1]);
        a + (b - a) * (at - k as f32)
    }

    /// Does it rain `ahead` metres from here?
    pub fn rain_at(&self, ahead: f32) -> bool {
        self.rain.iter().any(|r| ahead >= r.start && ahead < r.end)
    }
}

/// A stretch of road, from `start` to `end` ahead.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stretch {
    pub start: f32,
    pub end: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThingKind {
    /// Throws us at speed; can be jumped.
    #[default]
    Rock,
    /// Slows down, and now and then trips whoever is faster than
    /// [`MUD_SLIP_SPEED`].
    Mud,
    /// A burst of speed.
    Pad,
    /// Throws us into the air at speed; a straight landing gives a boost.
    Ramp,
}

/// Something that is always there on the road, `start..end` ahead and
/// `left..right` across.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Thing {
    pub kind: ThingKind,
    pub start: f32,
    pub end: f32,
    pub left: f32,
    pub right: f32,
}

/// The road drops: fly off it straight.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cliff {
    pub ahead: f32,
    pub drop: f32,
}

/// The hole of a broken bridge, `start..end` ahead (the start negative: we
/// are over it), with a beam to ride over.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bridge {
    pub start: f32,
    pub end: f32,
    pub beam_left: f32,
    pub beam_right: f32,
}

/// A place where a hazard can go off as riders come near.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Site {
    /// [`HazardKind::Tree`], `Boulder` or `Cattle`.
    pub kind: HazardKind,
    pub ahead: f32,
    /// -1: beside the road on the left, 1: on the right.
    pub side: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HazardKind {
    /// Can be jumped, throws us at speed.
    #[default]
    Tree,
    /// As a tree.
    Boulder,
    /// Charging towards us: throws us off, can't be jumped.
    Cattle,
    /// Makes whoever rides over it stumble; can be jumped.
    Vine,
    /// Flying at a rider.
    Lasso,
}

/// Something that went off or was cast, `start..end` ahead and `left..right`
/// across.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hazard {
    pub kind: HazardKind,
    pub start: f32,
    pub end: f32,
    pub left: f32,
    pub right: f32,
    /// How fast it moves along the road (cattle: negative, towards us).
    pub speed: f32,
    /// Trees and boulders: seconds until it lands (0: it lies there).
    pub lands_in: f32,
    /// We cast it: it does nothing to us.
    pub mine: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Orb {
    pub ahead: f32,
    pub x: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spell {
    /// Stops one kick, landing, vine or lasso.
    Shield,
    /// The next kick reaches twice as far to the side and breaks shields.
    Thunder,
    /// A burst of speed.
    Wind,
    /// Dropped behind us: the first one over it stumbles.
    Vine,
    /// Pulls the nearest rider ahead (up to [`LASSO_RANGE`]) off their horse.
    Lasso,
}

/// Another rider.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Other {
    /// The same number for the same rider all through the race.
    pub who: u32,
    pub ahead: f32,
    pub x: f32,
    pub speed: f32,
    pub side_speed: f32,
    /// Off the horse.
    pub on_foot: bool,
    pub airborne: bool,
    pub stumbling: bool,
    pub shield: bool,
    /// Their next kick is a Thunder Kick.
    pub thunder: bool,
}

impl Other {
    /// In the saddle and on the ground: tows us, holds us up, and can be
    /// kicked or landed on.
    pub fn riding(&self) -> bool {
        !self.on_foot && !self.airborne
    }
}

/// How the race stands.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Race {
    /// Seconds since GO.
    pub time: f32,
    /// The lap we are on, from 1, of so many.
    pub lap: u32,
    pub laps: u32,
    /// Metres to the finish.
    pub to_go: f32,
    /// How much of the race is behind us, 0 to 1.
    pub done: f32,
    /// Our place, from 1, of so many who started.
    pub place: u32,
    pub riders: u32,
    /// Metres to the nearest rider ahead and behind, however far.
    pub gap_ahead: Option<f32>,
    pub gap_behind: Option<f32>,
}

/// A short list, used as a slice: `view.riders.iter()`, `view.orbs.len()`,
/// `list.sort_unstable_by(…)`. Of our own: `List::<f32, 8>::new()`, `push`,
/// or `collect`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct List<T, const N: usize> {
    items: [T; N],
    len: usize,
}

impl<T: Copy + Default, const N: usize> List<T, N> {
    pub fn new() -> Self {
        Self {
            items: [T::default(); N],
            len: 0,
        }
    }

    /// Adds one at the end; once the list is full, nothing.
    pub fn push(&mut self, item: T) {
        if let Some(free) = self.items.get_mut(self.len) {
            *free = item;
            self.len += 1;
        }
    }
}

impl<T: Copy + Default, const N: usize> Default for List<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Default, const N: usize> FromIterator<T> for List<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        let mut list = Self::new();
        for item in items {
            list.push(item);
        }
        list
    }
}

impl<T, const N: usize> Deref for List<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.items[..self.len]
    }
}

impl<T, const N: usize> DerefMut for List<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.items[..self.len]
    }
}

impl View {
    /// Whether pumping the brake now helps to hold `want` metres a second, at
    /// most once every `gap` seconds.
    pub fn brake_for(&self, want: f32, gap: f32) -> bool {
        let pace = GALLOP_SPEED * (1.0 - self.me.brake);
        !self.me.on_foot
            && pace.max(self.me.speed) > want + 0.5
            && self.me.since_brake + 1e-3 >= gap
    }

    /// The steering that holds us on our line against the bend `ahead` metres
    /// from here, at our speed.
    pub fn steer_for_bend(&self, ahead: f32) -> f32 {
        if self.me.airborne {
            return 0.0;
        }
        let speed = self.me.speed;
        speed * speed * self.road.bend_at(ahead) * bend_push(self.road.rain_at(0.0))
            / steer_rate(speed)
    }

    /// The rider a kick on `side` (-1 left, 1 right) would hit now.
    pub fn kick_target(&self, side: f32) -> Option<&Other> {
        let reach = if self.me.thunder { THUNDER_REACH } else { 1.0 };
        let near = |o: &&Other| {
            let over = (o.x - self.me.x) * side;
            o.riding()
                && (-SIDE_KICK_BEHIND..=SIDE_KICK_AHEAD).contains(&o.ahead)
                && (SIDE_KICK_MIN..=SIDE_KICK_MAX * reach).contains(&over)
        };
        self.riders.iter().find(near)
    }
}
