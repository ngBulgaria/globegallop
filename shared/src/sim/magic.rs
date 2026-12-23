//! Magic in the sim: spell standing, orbs picked up, lassos flying and catching, vines.

use super::{Event, Sim, UnseatHow};
use crate::magic::{Entity, EntityKind, Spell, Standing, lasso_chance, lasso_target, pick_spell};
use crate::rider::Input;
use crate::tuning::*;
use crate::world::{passed, signed_delta};

/// Where a lasso is headed: at a rider (`None`: nobody was ahead in
/// range, so it flies straight on and catches nothing).
#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    pub(super) target: Option<u32>,
    pub(super) miss: f32,
}

/// Mixed into a rider's roll for their lasso's catch and miss side.
const LASSO_SALT: u64 = 0x0F1E_5EED_2C4E;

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

    /// The rider (index) a lasso from rider `i` would go at now, and
    /// how far ahead: the nearest mounted rider on the ground ahead within
    /// [`LASSO_RANGE`] (see [`lasso_target`]).
    pub fn lasso_target(&self, i: usize) -> Option<(usize, f32)> {
        let me = &self.riders[i];
        let targets = self
            .riders
            .iter()
            .enumerate()
            .filter(|&(j, o)| j != i && o.is_grounded_rider())
            .map(|(j, o)| (j as u32, o.s));
        lasso_target(me.s, targets).map(|(j, d)| (j as usize, d))
    }

    /// Rider `i` throws a lasso at `aim` (rider `j`, `distance` metres
    /// ahead): catch or miss is rolled now (by the distance, see
    /// [`lasso_chance`]); a miss flies past to a random side. With nobody
    /// to aim at it flies straight on, as far as a lasso reaches.
    pub(super) fn throw_lasso(&mut self, i: usize, aim: Option<(usize, f32)>) {
        let r = &self.riders[i];
        let mut roll = self.roll(r.id, LASSO_SALT);
        let hit = aim.is_some_and(|(_, distance)| roll.next_f32() < lasso_chance(distance));
        let side = if roll.chance(0.5) { 1.0 } else { -1.0 };
        let id = self.next_entity_id;
        self.next_entity_id = self.next_entity_id.wrapping_add(1);
        self.entities.push(Entity {
            id,
            kind: EntityKind::Lasso,
            s: r.s,
            x: r.x,
            ttl: match aim {
                Some(_) => LASSO_TTL,
                None => LASSO_RANGE / LASSO_SPEED,
            },
            owner: r.id,
        });
        let miss = if hit { 0.0 } else { side * LASSO_MISS_OFFSET };
        let target = aim.map(|(j, _)| self.riders[j].id);
        self.lassos.insert(id, Flight { target, miss });
    }

    /// Lassos fly on, homing on their target (or the spot beside it, for a
    /// miss). Reaching it, a catch pulls the target off (a shield stops it)
    /// unless they are in the air or already down by then. A lasso thrown
    /// with nobody ahead flies straight on until it is spent.
    pub(super) fn step_lassos(&mut self, events: &mut Vec<Event>) {
        let step = LASSO_SPEED * self.dt;
        let mut arrived = Vec::new();
        let mut gone = Vec::new();
        for e in self.entities.iter_mut() {
            if e.kind != EntityKind::Lasso {
                continue;
            }
            e.ttl -= self.dt;
            let Some(f) = self.lassos.get(&e.id).copied() else {
                gone.push(e.id);
                continue;
            };
            let Some(target) = f.target else {
                e.s += step as f64;
                if e.ttl <= 0.0 {
                    gone.push(e.id);
                }
                continue;
            };
            let Some(t) = self.riders.iter().find(|r| r.id == target) else {
                gone.push(e.id);
                continue;
            };
            let (aim_s, aim_x) = (t.s, t.x + f.miss);
            let ahead = signed_delta(e.s, aim_s);
            if ahead <= step {
                (e.s, e.x) = (aim_s, aim_x);
                gone.push(e.id);
                arrived.push((e.owner, target, f.miss));
            } else {
                e.x += (aim_x - e.x) * (step / ahead);
                e.s += step as f64;
                if e.ttl <= 0.0 {
                    gone.push(e.id);
                    events.push(Event::LassoMissed {
                        rider: target,
                        by: e.owner,
                    });
                }
            }
        }
        self.entities
            .retain(|e| e.kind != EntityKind::Lasso || !gone.contains(&e.id));
        for id in gone {
            self.lassos.remove(&id);
        }
        for (owner, target, miss) in arrived {
            let j = self.index_of(target);
            let i = self.index_of(owner);
            match (i, j) {
                (Some(i), Some(j)) if miss == 0.0 && self.riders[j].is_grounded_rider() => {
                    self.unseat(i, j, UnseatHow::Lasso, false, events);
                }
                _ => events.push(Event::LassoMissed {
                    rider: target,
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

    /// Phase 0: for each rider casting a held lasso this tick, whom it
    /// goes at and how far ahead (`None`: nobody in range, or no lasso),
    /// from positions before anyone moves.
    pub(super) fn lasso_aims(&self, inputs: &[Input]) -> Vec<Option<(usize, f32)>> {
        (0..self.riders.len())
            .map(|i| {
                let r = &self.riders[i];
                if inputs[i].pressed(Input::MAGIC) && r.held == Some(Spell::Lasso) {
                    self.lasso_target(i)
                } else {
                    None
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

    /// Phase 7: riders who cast a lasso throw it at the rider aimed at
    /// in phase 0 (or at nobody: straight on).
    pub(super) fn throw_lassos(&mut self, casters: &[usize], lasso_at: &[Option<(usize, f32)>]) {
        for &i in casters {
            self.throw_lasso(i, lasso_at[i]);
        }
    }
}
