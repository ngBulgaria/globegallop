//! Falling trees and rockfall: hazard sites going off, their trees and boulders falling,
//! crushing, and lying on the road. Cattle stampedes (M23): herds set off, charging down
//! the road against the riders and throwing off whoever they meet.

use super::{Event, Sim};
use crate::hazards::{HazardKind, stampede_band};
use crate::magic::{Entity, EntityKind};
use crate::obstacles::widest_gap;
use crate::tuning::*;
use crate::world::{ROAD_HALF_WIDTH, passed, signed_delta};

/// Where a falling tree or boulder is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HazardPhase {
    Falling,
    /// On the road, in the way.
    Down,
    /// Cleared away (a tree's entity stays while its site re-arms, so
    /// clients know not to draw it standing).
    Gone,
}

/// The phase of a tree or boulder entity, from its `ttl`.
pub fn hazard_phase(e: &Entity) -> HazardPhase {
    let after_down = if e.kind == EntityKind::Tree {
        HAZARD_REARM_TIME
    } else {
        0.0
    };
    if e.ttl > after_down + HAZARD_DOWN_TIME {
        HazardPhase::Falling
    } else if e.ttl > after_down {
        HazardPhase::Down
    } else {
        HazardPhase::Gone
    }
}

/// What a tree or boulder entity covers once down: sideways range and
/// reach along the road.
pub fn hazard_extent(e: &Entity) -> (f32, f32, f32) {
    if e.kind == EntityKind::Tree {
        let side = if e.x < 0.0 { -1.0 } else { 1.0 };
        let tip = e.x - side * TREE_LENGTH;
        (e.x.min(tip), e.x.max(tip), TRUNK_REACH)
    } else {
        (
            e.x - ROCK_HIT_HALF_WIDTH,
            e.x + ROCK_HIT_HALF_WIDTH,
            ROCK_REACH,
        )
    }
}

/// Where a herd of cattle is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampedePhase {
    /// Charging down the road: whoever it meets is thrown off.
    Running,
    /// Turning off the road, harmless.
    Leaving,
    /// Off the road, the spot re-arming (the entity stays so clients don't
    /// draw the herd grazing at its spot meanwhile).
    Gone,
}

/// The phase of a stampede entity, from its `ttl`.
pub fn stampede_phase(e: &Entity) -> StampedePhase {
    if e.ttl > STAMPEDE_LEAVE_TIME + STAMPEDE_REARM_TIME {
        StampedePhase::Running
    } else if e.ttl > STAMPEDE_REARM_TIME {
        StampedePhase::Leaving
    } else {
        StampedePhase::Gone
    }
}

/// The ground a running herd covers: sideways range (with half a horse's
/// margin) and from its front to its back along the road.
pub fn stampede_extent(e: &Entity) -> (f32, f32, f64, f64) {
    let (lo, hi) = stampede_band(e.x);
    (
        lo - STAMPEDE_HIT_MARGIN,
        hi + STAMPEDE_HIT_MARGIN,
        e.s,
        e.s + STAMPEDE_DEPTH as f64,
    )
}

impl Sim {
    /// Hazard sites re-arm, go off when a mounted rider comes within their
    /// trigger distance (a tree, or boulders spread so a line stays free),
    /// and their trees and boulders fall, crush whoever is under them as
    /// they land, then lie on the road like rocks: faster than
    /// [`ROCK_SAFE_SPEED`] throws you off, slower is a stumble, jumping
    /// clears them.
    pub(super) fn step_hazards(&mut self, before: &[f64], events: &mut Vec<Event>) {
        self.set_off_hazard_sites();
        self.step_hazard_entities(before, events);
        self.set_off_stampedes();
        self.step_stampedes(events);
    }

    /// Herds a mounted rider came within trigger distance of (and not
    /// running or re-arming) start charging down the road, unless someone
    /// is too close to react or where the herd would appear: then it waits.
    fn set_off_stampedes(&mut self) {
        let mut herds: Vec<_> = self
            .riders
            .iter()
            .filter(|r| r.is_mounted())
            .flat_map(|r| {
                self.world
                    .stampedes_near(r.s, STAMPEDE_TRIGGER_MAX)
                    .into_iter()
                    .filter(move |h| {
                        let d = signed_delta(r.s, h.s);
                        d > 0.0 && d <= h.trigger
                    })
            })
            .filter(|h| !self.hazard_timers.contains_key(&h.id))
            .filter(|h| {
                !self.riders.iter().any(|r| {
                    let d = signed_delta(r.s, h.s);
                    d > -(STAMPEDE_DEPTH + 1.0) && d < STAMPEDE_CLEAR_START
                })
            })
            .collect();
        herds.sort_by_key(|h| h.id);
        herds.dedup_by_key(|h| h.id);
        for herd in herds {
            let ttl = STAMPEDE_RUN_TIME + STAMPEDE_LEAVE_TIME + STAMPEDE_REARM_TIME;
            self.hazard_timers.insert(herd.id, ttl);
            self.entities.push(Entity {
                id: self.next_entity_id,
                kind: EntityKind::Stampede,
                s: herd.s,
                x: herd.x(),
                ttl,
                owner: herd.id,
            });
            self.next_entity_id = self.next_entity_id.wrapping_add(1);
        }
    }

    /// Herds charge on (and off the road at the end); a running herd throws
    /// off every mounted rider inside it, on the ground or in the air (it
    /// can't be jumped).
    fn step_stampedes(&mut self, events: &mut Vec<Event>) {
        let dt = self.dt;
        let riders = &mut self.riders;
        self.entities.retain_mut(|e| {
            if e.kind != EntityKind::Stampede {
                return true;
            }
            e.ttl -= dt;
            if e.ttl <= 0.0 {
                return false;
            }
            let phase = stampede_phase(e);
            if phase != StampedePhase::Gone {
                e.s -= (STAMPEDE_SPEED * dt) as f64;
            }
            if phase != StampedePhase::Running {
                return true;
            }
            let (lo, hi, front, back) = stampede_extent(e);
            for r in riders.iter_mut() {
                if r.is_mounted() && (lo..=hi).contains(&r.x) && (front..=back).contains(&r.s) {
                    r.trampled_by_herd();
                    events.push(Event::HazardHit {
                        rider: r.id,
                        hazard: HazardKind::Stampede,
                        thrown: true,
                    });
                }
            }
            true
        });
    }

    /// Sites re-arm; armed sites a mounted rider came within trigger
    /// distance of go off: a tree starts falling, or boulders come down
    /// spread so a line stays free.
    fn set_off_hazard_sites(&mut self) {
        let dt = self.dt;
        self.hazard_timers.retain(|_, t| {
            *t -= dt;
            *t > 0.0
        });
        // Armed sites that a mounted rider came within trigger distance of
        // (in id order, each once).
        let mut sites: Vec<_> = self
            .riders
            .iter()
            .filter(|r| r.is_mounted())
            .flat_map(|r| {
                self.world
                    .sites_near(r.s, HAZARD_TRIGGER_MAX)
                    .into_iter()
                    .filter(move |site| {
                        let d = signed_delta(r.s, site.s);
                        d > 0.0 && d <= site.trigger
                    })
            })
            .filter(|site| !self.hazard_timers.contains_key(&site.id))
            .collect();
        sites.sort_by_key(|site| site.id);
        sites.dedup_by_key(|site| site.id);
        for site in sites {
            self.hazard_timers.insert(
                site.id,
                HAZARD_FALL_TIME + HAZARD_DOWN_TIME + HAZARD_REARM_TIME,
            );
            match site.kind {
                HazardKind::Tree => {
                    let e = self.hazard_entity(EntityKind::Tree, site.s, site.root_x(), site.id);
                    self.entities.push(e);
                }
                HazardKind::Rockfall => {
                    let mut rng = self.roll(site.id, 0x0F_A115);
                    let count = rng.range_usize(ROCKFALL_MIN, ROCKFALL_MAX);
                    let mut placed: Vec<(f64, f32)> = Vec::new();
                    for _ in 0..count {
                        for _ in 0..5 {
                            let s = site.s + rng.range(0.0, ROCKFALL_SPREAD) as f64;
                            let x = rng.range(-ROAD_HALF_WIDTH + 1.0, ROAD_HALF_WIDTH - 1.0);
                            let mut blocked: Vec<(f32, f32)> = placed
                                .iter()
                                .map(|&(_, x)| (x - ROCK_HIT_HALF_WIDTH, x + ROCK_HIT_HALF_WIDTH))
                                .collect();
                            blocked.push((x - ROCK_HIT_HALF_WIDTH, x + ROCK_HIT_HALF_WIDTH));
                            if widest_gap(&mut blocked) >= CLEAR_LINE {
                                placed.push((s, x));
                                break;
                            }
                        }
                    }
                    for (s, x) in placed {
                        let e = self.hazard_entity(EntityKind::Boulder, s, x, site.id);
                        self.entities.push(e);
                    }
                }
                // Herds are not sites (see `set_off_stampedes`).
                HazardKind::Stampede => {}
            }
        }
    }

    /// Trees and boulders fall, crush whoever is under them as they land,
    /// then lie on the road like rocks until cleared.
    fn step_hazard_entities(&mut self, before: &[f64], events: &mut Vec<Event>) {
        let dt = self.dt;
        let riders = &mut self.riders;
        self.entities.retain_mut(|e| {
            if !matches!(e.kind, EntityKind::Tree | EntityKind::Boulder) {
                return true;
            }
            let was = hazard_phase(e);
            e.ttl -= dt;
            if e.ttl <= 0.0 {
                return false;
            }
            let now = hazard_phase(e);
            let (lo, hi, reach) = hazard_extent(e);
            let hazard = if e.kind == EntityKind::Tree {
                HazardKind::Tree
            } else {
                HazardKind::Rockfall
            };
            let landing = was == HazardPhase::Falling && now == HazardPhase::Down;
            for (j, r) in riders.iter_mut().enumerate() {
                if !r.is_grounded_rider() || !(lo..=hi).contains(&r.x) {
                    continue;
                }
                let crushed = landing && signed_delta(e.s, r.s).abs() <= reach + 0.5;
                let ran_into = now == HazardPhase::Down && passed(before[j], r.s, e.s, reach);
                if crushed || (ran_into && r.speed > ROCK_SAFE_SPEED) {
                    r.knock_off();
                    events.push(Event::HazardHit {
                        rider: r.id,
                        hazard,
                        thrown: true,
                    });
                } else if ran_into && r.stumble == 0.0 {
                    r.trip();
                    events.push(Event::HazardHit {
                        rider: r.id,
                        hazard,
                        thrown: false,
                    });
                }
            }
            true
        });
    }

    /// A tree or boulder entity; its `owner` is the site's id.
    pub(super) fn hazard_entity(&mut self, kind: EntityKind, s: f64, x: f32, site: u32) -> Entity {
        let ttl = match kind {
            EntityKind::Tree => HAZARD_FALL_TIME + HAZARD_DOWN_TIME + HAZARD_REARM_TIME,
            _ => HAZARD_FALL_TIME + HAZARD_DOWN_TIME,
        };
        let e = Entity {
            id: self.next_entity_id,
            kind,
            s,
            x,
            ttl,
            owner: site,
        };
        self.next_entity_id = self.next_entity_id.wrapping_add(1);
        e
    }
}
