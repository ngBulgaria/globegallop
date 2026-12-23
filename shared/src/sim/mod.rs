//! The whole game state and its fixed-tick update ([`Sim::step`]), split by job:
//! - `kicks.rs`: kick aim and targets, unseats with points, bounty and the kick boost;
//! - `pack.rs`: herds, luck for the back, gaps, pull, the slipstream (wake), solid horses;
//! - `magic.rs`: spell standing, orbs, lassos, vines;
//! - `hazards.rs`: falling trees and rockfall;
//! - `spawn.rs`: spawn points, joining behind a herd, a fresh horse after a fall;
//! - `events.rs`: what a tick reports.
//!
//! This file holds the state, the roster (adding and removing riders) and
//! the step itself; rocks, mud, pads and cliffs are handled per rider in
//! [`Rider::step`]. Runs offline in the browser (WASM) and on the server.

use std::collections::BTreeMap;

use crate::magic::{Entity, Spell};
use crate::rider::{Input, Rider, Surroundings};
use crate::rng::Rng;
use crate::tuning::*;
use crate::world::{World, signed_delta};

mod events;
mod hazards;
mod kicks;
mod magic;
mod pack;
mod spawn;
#[cfg(test)]
mod tests;

pub use events::{Event, UnseatHow};
pub use hazards::{
    HazardPhase, StampedePhase, hazard_extent, hazard_phase, stampede_extent, stampede_phase,
};
pub use kicks::{in_kick_reach, kick_aim};
use magic::Flight;

#[derive(Debug, Clone)]
pub struct Sim {
    pub world: World,
    pub riders: Vec<Rider>,
    /// Seconds per tick.
    pub dt: f32,
    pub tick: u64,
    /// Things spells left on the road.
    pub entities: Vec<Entity>,
    /// Taken orbs (by id) → seconds until they are back.
    orb_timers: BTreeMap<u32, f32>,
    /// Hazard sites that went off (by id) → seconds until they can go off
    /// again.
    hazard_timers: BTreeMap<u32, f32>,
    seed: u64,
    rng: Rng,
    next_id: u32,
    next_entity_id: u32,
    /// Riders off their horse (by id) → a herd mate (by id) seen on the
    /// first tick they were down (`None`: they were alone), so the fresh
    /// horse comes behind that herd even after it rode on more than a herd
    /// gap away (5 s at full speed is 110 m).
    herd_mates: BTreeMap<u32, Option<u32>>,
    /// Lassos in flight (by entity id): whom they go at and how far to
    /// the side they pass (0: a hit).
    lassos: BTreeMap<u32, Flight>,
    /// Race rules (M19): half the pull, and a fresh horse after a fall
    /// comes where you fell rather than behind your herd.
    race: bool,
}

/// What phase 2 of a step (everyone moving) leaves for the later phases:
/// rider indices.
#[derive(Default)]
struct Moved {
    /// A kick landed (checked for a hit).
    kicks_landing: Vec<usize>,
    /// Came down from a jump (checked for landing on someone).
    landings: Vec<usize>,
    /// Cast a vine (dropped behind them).
    vines: Vec<usize>,
    /// Cast a lasso (thrown at the rider aimed at in phase 0).
    lassos: Vec<usize>,
}

/// The rider that rider `i` claims their kick went at (see
/// [`Sim::step_claimed`]); none when no claims were given.
fn claim(claims: &[Option<u32>], i: usize) -> Option<u32> {
    claims.get(i).copied().flatten()
}

impl Sim {
    pub fn new(world: World, seed: u64, tick_rate: u32) -> Self {
        Self {
            orb_timers: BTreeMap::new(),
            hazard_timers: BTreeMap::new(),
            world,
            riders: Vec::new(),
            dt: 1.0 / tick_rate.max(1) as f32,
            tick: 0,
            entities: Vec::new(),
            seed,
            rng: Rng::new(seed ^ 0x5EED_0F51_13A5),
            next_id: 1,
            next_entity_id: 1,
            herd_mates: BTreeMap::new(),
            lassos: BTreeMap::new(),
            race: false,
        }
    }

    /// A sim under race rules, for [`crate::race::Race`].
    pub fn racing(world: World, seed: u64, tick_rate: u32) -> Self {
        Self {
            race: true,
            ..Self::new(world, seed, tick_rate)
        }
    }

    /// Under race rules (see [`Sim::racing`]).
    pub fn is_race(&self) -> bool {
        self.race
    }

    /// A tick in which nobody moves (riders waiting on the grid).
    pub fn wait(&mut self) {
        self.tick += 1;
    }

    /// Randomness for one rider's event this tick: seeded from the world
    /// seed, the tick and the rider id, so it never depends on call order.
    fn roll(&self, rider: u32, salt: u64) -> Rng {
        Rng::new(
            self.seed
                ^ self.tick.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (rider as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ salt,
        )
    }

    pub fn index_of(&self, id: u32) -> Option<usize> {
        self.riders.iter().position(|r| r.id == id)
    }

    pub fn rider(&self, id: u32) -> Option<&Rider> {
        self.riders.iter().find(|r| r.id == id)
    }

    /// Adds a rider at an exact spot; returns its id.
    pub fn add_rider_at(&mut self, s: f64, x: f32) -> u32 {
        let id = self.next_id;
        self.add_rider_as(id, s, x);
        id
    }

    /// Adds a rider under an id nobody here has had yet (a race's players
    /// keep the id they have in their room).
    pub fn add_rider_as(&mut self, id: u32, s: f64, x: f32) {
        self.next_id = self.next_id.max(id + 1);
        self.riders.push(Rider::new(id, s.max(0.0), x));
    }

    /// Adds a rider at a spawn point (behind a group, if there is one).
    pub fn spawn_rider(&mut self) -> u32 {
        let (s, x) = self.spawn_point(None);
        let id = self.add_rider_at(s, x);
        let i = self.riders.len() - 1;
        self.riders[i].respawn(s, x);
        id
    }

    pub fn remove_rider(&mut self, id: u32) {
        self.riders.retain(|r| r.id != id);
        self.herd_mates
            .retain(|&k, mate| k != id && *mate != Some(id));
    }

    /// Advances the game one tick. `inputs[i]` belongs to `riders[i]`.
    pub fn step(&mut self, inputs: &[Input]) -> Vec<Event> {
        self.step_claimed(inputs, &[])
    }

    /// [`Sim::step`], where `claims[i]` (if given) is the rider that rider
    /// `i` kicked at on their screen this tick: online, the server takes the
    /// kicker's word within [`KICK_LEEWAY`] (see [`Sim::claimed_target`]).
    pub fn step_claimed(&mut self, inputs: &[Input], claims: &[Option<u32>]) -> Vec<Event> {
        assert_eq!(inputs.len(), self.riders.len(), "one input per rider");
        let mut events = Vec::new();
        self.note_herd_mates();

        // 0. Whom a lasso cast this tick goes at is decided now
        //    (nobody ahead in range: it flies straight on).
        let lasso_at = self.lasso_aims(inputs);

        // 1. Where kicks pressed this tick would go, pull, slipstream and the
        //    room between the horses, all from positions before anyone moves.
        let aims = self.kick_aims(inputs, claims);
        let by_road = self.by_road();
        let around: Vec<Surroundings> = (0..self.riders.len())
            .map(|i| self.surroundings_by(&by_road, i))
            .collect();
        let before: Vec<f64> = self.riders.iter().map(|r| r.s).collect();

        // 2. Every rider moves; kicks and jumps start, run and end; spells are cast.
        let moved = self.move_riders(inputs, &aims, &around, &mut events);

        // 3-6. Kicks land, jumps come down on riders, gallopers trample
        //      fallen riders, mud slips.
        self.resolve_kicks(&moved.kicks_landing, claims, &mut events);
        self.resolve_landings(&moved.landings, &mut events);
        self.trample(&mut events);
        self.mud_slips(&mut events);

        // 7. Magic: vines trip riders, new vines are dropped, orbs are picked up.
        //    Hazards go off, fall, crush and trip.
        self.step_vines(&before, &mut events);
        self.step_hazards(&before, &mut events);
        self.drop_vines(&moved.vines);
        self.throw_lassos(&moved.lassos, &lasso_at);
        self.step_lassos(&mut events);
        self.step_orbs(&before, &mut events);

        // 8. Too long off the horse: a fresh horse behind your herd (in a
        //    race, where you fell).
        self.respawn_downed(&mut events);

        // Chunks of road nobody is near any more are dropped.
        self.world.keep_near(self.riders.iter().map(|r| r.s));
        self.tick += 1;
        events
    }

    /// Phase 2: every rider takes their step; what happened becomes events,
    /// and what the later phases act on is collected.
    fn move_riders(
        &mut self,
        inputs: &[Input],
        aims: &[f32],
        around: &[Surroundings],
        events: &mut Vec<Event>,
    ) -> Moved {
        let mut moved = Moved::default();
        for (i, input) in inputs.iter().enumerate() {
            let r = &mut self.riders[i];
            let o = r.step(input, aims[i], &around[i], &self.world, self.dt);
            Event::from_outcome(r.id, &o, events);
            if o.kick_landed {
                moved.kicks_landing.push(i);
            }
            if o.landed {
                moved.landings.push(i);
            }
            match o.cast {
                Some(Spell::Vine) => moved.vines.push(i),
                Some(Spell::Lasso) => moved.lassos.push(i),
                _ => {}
            }
        }
        moved
    }

    /// Phase 5: galloping over a fallen rider who is up on their feet
    /// tramples them (jumping over them does not).
    fn trample(&mut self, events: &mut Vec<Event>) {
        for j in 0..self.riders.len() {
            let victim = &self.riders[j];
            if victim.is_mounted() || victim.stun > 0.0 || victim.speed > 0.0 {
                continue;
            }
            let (vs, vx) = (victim.s, victim.x);
            let trampler = self.riders.iter().enumerate().find(|&(i, r)| {
                i != j
                    && r.is_grounded_rider()
                    && r.speed > TRAMPLE_MIN_SPEED
                    && signed_delta(r.s, vs).abs() <= TRAMPLE_REACH
                    && (r.x - vx).abs() <= TRAMPLE_HALF_WIDTH
            });
            if let Some((_, r)) = trampler {
                let by = r.id;
                let victim = &mut self.riders[j];
                victim.trampled();
                events.push(Event::Trampled {
                    rider: victim.id,
                    by,
                });
            }
        }
    }

    /// Phase 6: too fast through mud now and then slips.
    fn mud_slips(&mut self, events: &mut Vec<Event>) {
        for i in 0..self.riders.len() {
            let r = &self.riders[i];
            if r.is_grounded_rider()
                && r.speed > MUD_SLIP_SPEED
                && r.stumble == 0.0
                && self.world.mud_at(r.s, r.x)
                && self
                    .roll(r.id, 0x5119)
                    .chance(MUD_SLIPS_PER_S * self.dt * self.slip_luck(i))
            {
                let r = &mut self.riders[i];
                r.trip();
                events.push(Event::Slipped { rider: r.id });
            }
        }
    }

    /// Phase 8: too long off the horse, a fresh horse behind your herd.
    fn respawn_downed(&mut self, events: &mut Vec<Event>) {
        for i in 0..self.riders.len() {
            if !self.riders[i].is_mounted() && self.riders[i].down_time >= RESPAWN_AFTER {
                let id = self.riders[i].id;
                let (s, x) = self.rejoin_point(i);
                self.riders[i].respawn(s, x);
                events.push(Event::Respawned { rider: id });
            }
        }
    }
}
