//! Magic in the sim: spell standing, orbs picked up, Fire Rockets flying and hitting, vines.

use super::{Event, Sim, UnseatHow};
use crate::magic::{Entity, EntityKind, Spell, Standing, pick_spell, rocket_chance, rocket_target};
use crate::rider::Input;
use crate::tuning::*;
use crate::world::{passed, signed_delta};

/// Where a Fire Rocket is headed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    pub(super) target: u32,
    pub(super) miss: f32,
}

/// Mixed into a rider's roll for their rocket's hit and miss side.
const ROCKET_SALT: u64 = 0x0F1E_5EED_2C4E;

impl Sim {
    /// How rider `i`'s situation weighs the spell they get: the top streak
    /// among riders within [`LEADER_RADIUS`] (at least [`LEADER_MIN_STREAK`])
    /// is the leader; far behind the nearest rider ahead, or in the back
    /// third of a herd (luck for the back, M15 E), counts as far behind.
    pub fn standing(&self, i: usize) -> Standing {
        let me = &self.riders[i];
        let top = self.riders.iter().enumerate().all(|(j, o)| {
            j == i || signed_delta(me.s, o.s).abs() > LEADER_RADIUS || o.streak < me.streak
        });
        if me.streak >= LEADER_MIN_STREAK && top {
            Standing::Leader
        } else if self.gaps(i).0.is_some_and(|ahead| ahead > FAR_BEHIND) || self.at_back_of_herd(i)
        {
            Standing::FarBehind
        } else {
            Standing::Normal
        }
    }

    /// Is the orb with this id there to be picked up?
    pub fn orb_available(&self, id: u32) -> bool {
        !self.orb_timers.contains_key(&id)
    }

    /// The rider (index) a Fire Rocket from rider `i` would go at now, and
    /// how far ahead: the nearest mounted rider on the ground ahead within
    /// [`ROCKET_RANGE`] (see [`rocket_target`]).
    pub fn rocket_target(&self, i: usize) -> Option<(usize, f32)> {
        let me = &self.riders[i];
        let targets = self
            .riders
            .iter()
            .enumerate()
            .filter(|&(j, o)| j != i && o.is_grounded_rider())
            .map(|(j, o)| (j as u32, o.s));
        rocket_target(me.s, targets).map(|(j, d)| (j as usize, d))
    }

    /// Rider `i` fires a rocket at rider `j`, `distance` metres ahead: hit or
    /// miss is rolled now (by the distance, see [`rocket_chance`]); a miss
    /// flies past to a random side.
    pub(super) fn fire_rocket(&mut self, i: usize, j: usize, distance: f32) {
        let r = &self.riders[i];
        let mut roll = self.roll(r.id, ROCKET_SALT);
        let hit = roll.next_f32() < rocket_chance(distance);
        let side = if roll.chance(0.5) { 1.0 } else { -1.0 };
        let id = self.next_entity_id;
        self.next_entity_id = self.next_entity_id.wrapping_add(1);
        self.entities.push(Entity {
            id,
            kind: EntityKind::Rocket,
            s: r.s,
            x: r.x,
            ttl: ROCKET_TTL,
            owner: r.id,
        });
        let miss = if hit { 0.0 } else { side * ROCKET_MISS_OFFSET };
        let target = self.riders[j].id;
        self.rockets.insert(id, Flight { target, miss });
    }

    /// Rockets fly on, homing on their target (or the spot beside it, for a
    /// miss). Reaching it, a hit knocks the target off (a shield stops it)
    /// unless they are in the air or already down by then.
    pub(super) fn step_rockets(&mut self, events: &mut Vec<Event>) {
        let step = ROCKET_SPEED * self.dt;
        let mut arrived = Vec::new();
        let mut gone = Vec::new();
        for e in self.entities.iter_mut() {
            if e.kind != EntityKind::Rocket {
                continue;
            }
            e.ttl -= self.dt;
            let flight = self.rockets.get(&e.id).copied();
            let target = flight.and_then(|f| self.riders.iter().find(|r| r.id == f.target));
            let (Some(f), Some(t)) = (flight, target) else {
                gone.push(e.id);
                continue;
            };
            let (aim_s, aim_x) = (t.s, t.x + f.miss);
            let ahead = signed_delta(e.s, aim_s);
            if ahead <= step {
                (e.s, e.x) = (aim_s, aim_x);
                gone.push(e.id);
                arrived.push((e.owner, f));
            } else {
                e.x += (aim_x - e.x) * (step / ahead);
                e.s += step as f64;
                if e.ttl <= 0.0 {
                    gone.push(e.id);
                    events.push(Event::RocketMissed {
                        rider: f.target,
                        by: e.owner,
                    });
                }
            }
        }
        self.entities
            .retain(|e| e.kind != EntityKind::Rocket || !gone.contains(&e.id));
        for id in gone {
            self.rockets.remove(&id);
        }
        for (owner, f) in arrived {
            let j = self.index_of(f.target);
            let i = self.index_of(owner);
            match (i, j) {
                (Some(i), Some(j)) if f.miss == 0.0 && self.riders[j].is_grounded_rider() => {
                    self.unseat(i, j, UnseatHow::Rocket, false, events);
                }
                _ => events.push(Event::RocketMissed {
                    rider: f.target,
                    by: owner,
                }),
            }
        }
    }

    /// Vines run out, and each trips the first mounted rider on the ground
    /// (other than its caster) who rode over it this tick; a shield stops it.
    pub(super) fn step_vines(&mut self, before: &[f64], events: &mut Vec<Event>) {
        let dt = self.dt;
        let riders = &mut self.riders;
        self.entities.retain_mut(|e| {
            if e.kind != EntityKind::Vine {
                return true;
            }
            e.ttl -= dt;
            if e.ttl <= 0.0 {
                return false;
            }
            let victim = riders.iter().enumerate().position(|(j, r)| {
                r.id != e.owner
                    && r.is_grounded_rider()
                    && passed(before[j], r.s, e.s, VINE_REACH)
                    && (r.x - e.x).abs() <= VINE_HALF_WIDTH
            });
            let Some(j) = victim else {
                return true;
            };
            let r = &mut riders[j];
            if r.pop_shield() {
                events.push(Event::ShieldBlocked {
                    rider: r.id,
                    by: e.owner,
                });
            } else {
                r.trip();
                events.push(Event::Stumbled {
                    rider: r.id,
                    by: e.owner,
                });
            }
            false
        });
    }

    /// Orbs come back after a while; a mounted rider with an empty slot who
    /// rode through one gets a spell picked for their standing.
    pub(super) fn step_orbs(&mut self, before: &[f64], events: &mut Vec<Event>) {
        let dt = self.dt;
        self.orb_timers.retain(|_, t| {
            *t -= dt;
            *t > 0.0
        });
        for i in 0..self.riders.len() {
            let r = &self.riders[i];
            if !r.is_mounted() || r.held.is_some() {
                continue;
            }
            let from = before[i].min(r.s) - ORB_RADIUS as f64;
            let span = signed_delta(before[i], r.s).abs() + 2.0 * ORB_RADIUS;
            let Some(orb) = self.world.orbs_near(from, span).into_iter().find(|o| {
                self.orb_available(o.id)
                    && passed(before[i], r.s, o.s, ORB_RADIUS)
                    && (r.x - o.x).abs() <= ORB_RADIUS
            }) else {
                continue;
            };
            let id = r.id;
            let mut rng = self.roll(id, orb.id as u64);
            let spell = pick_spell(&mut rng, self.standing(i));
            self.orb_timers
                .insert(orb.id, rng.range(ORB_RESPAWN_MIN, ORB_RESPAWN_MAX));
            self.riders[i].pick_up(spell);
            events.push(Event::SpellPicked { rider: id, spell });
        }
    }

    /// Ids of orbs taken and not back yet.
    pub fn taken_orbs(&self) -> impl Iterator<Item = u32> + '_ {
        self.orb_timers.keys().copied()
    }

    /// Phase 0: for each rider casting a held Fire Rocket this tick, whom it
    /// goes at and how far ahead (`None`: nobody in range, or no rocket).
    pub(super) fn rocket_aims(&self, inputs: &[Input]) -> Vec<Option<(usize, f32)>> {
        (0..self.riders.len())
            .map(|i| {
                let r = &self.riders[i];
                if inputs[i].pressed(Input::MAGIC) && r.held == Some(Spell::Rocket) {
                    self.rocket_target(i)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Phase 0: a Fire Rocket with nobody to go at stays held: the magic
    /// press is dropped from that rider's input.
    pub(super) fn hold_unaimed_rockets(
        &self,
        inputs: &[Input],
        rocket_at: &[Option<(usize, f32)>],
    ) -> Vec<Input> {
        inputs
            .iter()
            .enumerate()
            .map(|(i, &input)| {
                if self.riders[i].held == Some(Spell::Rocket) && rocket_at[i].is_none() {
                    Input {
                        buttons: input.buttons & !Input::MAGIC,
                        ..input
                    }
                } else {
                    input
                }
            })
            .collect()
    }

    /// Phase 7: riders who cast a vine drop it on the road behind them.
    pub(super) fn drop_vines(&mut self, casters: &[usize]) {
        for &i in casters {
            let r = &self.riders[i];
            let entity = Entity {
                id: self.next_entity_id,
                kind: EntityKind::Vine,
                s: (r.s - VINE_DROP_BEHIND as f64).max(0.0),
                x: r.x,
                ttl: VINE_TIME,
                owner: r.id,
            };
            self.next_entity_id = self.next_entity_id.wrapping_add(1);
            self.entities.push(entity);
        }
    }

    /// Phase 7: riders who cast a Fire Rocket fire it at the rider aimed at
    /// in phase 0.
    pub(super) fn fire_rockets(&mut self, casters: &[usize], rocket_at: &[Option<(usize, f32)>]) {
        for &i in casters {
            if let Some((j, distance)) = rocket_at[i] {
                self.fire_rocket(i, j, distance);
            }
        }
    }
}
