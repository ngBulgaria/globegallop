//! Riding with others: herds and herd mates, luck for the back, gaps, the pull toward riders
//! ahead, the slipstream (wake) and the room between solid horses.

use super::Sim;
use crate::by_road::ByRoad;
use crate::contact::{Body, Room, room_among};
use crate::herds::{Herd, herds};
use crate::rider::Surroundings;
use crate::tuning::*;
use crate::world::signed_delta;

impl Sim {
    /// Riders who are down and have no herd mate noted yet get one (the
    /// herd they fell from); riders back on a horse drop theirs.
    pub(super) fn note_herd_mates(&mut self) {
        let riders = &self.riders;
        self.herd_mates
            .retain(|id, _| riders.iter().any(|r| r.id == *id && !r.is_mounted()));
        for i in 0..self.riders.len() {
            let id = self.riders[i].id;
            if !self.riders[i].is_mounted() && !self.herd_mates.contains_key(&id) {
                let mate = self.herd_mate(i).map(|k| self.riders[k].id);
                self.herd_mates.insert(id, mate);
            }
        }
    }

    /// The nearest other rider in rider `i`'s herd, if any.
    pub(super) fn herd_mate(&self, i: usize) -> Option<usize> {
        let me = self.riders[i].s;
        self.herd_of(i)?
            .members
            .into_iter()
            .filter(|&m| m != i)
            .min_by(|&a, &b| {
                let da = signed_delta(me, self.riders[a].s).abs();
                let db = signed_delta(me, self.riders[b].s).abs();
                da.total_cmp(&db).then(a.cmp(&b))
            })
    }

    /// Rider `i`'s herd (everyone counts).
    pub fn herd_of(&self, i: usize) -> Option<Herd> {
        herds(&self.riders, |_| true)
            .into_iter()
            .find(|h| h.contains(i))
    }

    /// Luck for the back: rider `i` rides in the back third of a herd of at
    /// least [`LUCK_HERD_MIN`].
    pub fn at_back_of_herd(&self, i: usize) -> bool {
        self.herd_of(i).is_some_and(|h| {
            h.len() >= LUCK_HERD_MIN && h.rank(i).is_some_and(|rank| rank * 3 < h.len())
        })
    }

    /// Mud slips are rarer at the back of a herd (luck for the back).
    pub(super) fn slip_luck(&self, i: usize) -> f32 {
        if self.at_back_of_herd(i) {
            LUCK_SLIP_FACTOR
        } else {
            1.0
        }
    }

    /// The riders in road order as they stand now (for the `_by` lookups,
    /// when many riders are asked about at once).
    pub fn by_road(&self) -> ByRoad {
        ByRoad::new(&self.riders)
    }

    /// Distances to the nearest other rider ahead of and behind rider `i`,
    /// or `None` when there's nobody that way.
    pub fn gaps(&self, i: usize) -> (Option<f32>, Option<f32>) {
        self.gaps_by(&self.by_road(), i)
    }

    /// [`Sim::gaps`] from riders in road order: the first one at or ahead
    /// of us (not us) and the last one behind.
    pub fn gaps_by(&self, by: &ByRoad, i: usize) -> (Option<f32>, Option<f32>) {
        let me = self.riders[i].s;
        let (behind, ahead) = by.split(me);
        let d = |j: usize| signed_delta(me, self.riders[j].s);
        (
            ahead.iter().find(|&&j| j != i).map(|&j| d(j)),
            behind.last().map(|&j| -d(j)),
        )
    }

    /// Pull, slipstream and room for rider `i` (see [`Surroundings`]).
    pub fn surroundings(&self, i: usize) -> Surroundings {
        self.surroundings_by(&self.by_road(), i)
    }

    /// [`Sim::surroundings`] from riders in road order.
    pub fn surroundings_by(&self, by: &ByRoad, i: usize) -> Surroundings {
        Surroundings {
            pull: self.pull_by(by, i),
            wake: self.wake_by(by, i),
            room: self.room_by(by, i),
        }
    }

    /// The room the horses around leave rider `i` (M42, see
    /// [`crate::contact`]): only riding ones count, and only for a riding one.
    fn room_by(&self, by: &ByRoad, i: usize) -> Room {
        let me = &self.riders[i];
        if !me.is_grounded_rider() {
            return Room::default();
        }
        let near = by.within(me.s, -BESIDE_LENGTH, HOLD_LOOK).iter();
        let others = near.filter(|&&j| j != i).map(|&j| &self.riders[j]);
        room_among(
            me.id,
            me.speed,
            self.dt,
            others.filter(|o| o.is_grounded_rider()).map(|o| Body {
                id: o.id,
                ahead: signed_delta(me.s, o.s),
                aside: o.x - me.x,
                speed: o.speed,
            }),
        )
    }

    /// Speed multiplier for rider `i`: none within [`PULL_START`] of the
    /// nearest rider ahead, else growing with that gap up to `1 + PULL_MAX`
    /// (in a race `1 + RACE_PULL_MAX`).
    /// Only riders ahead pull (riders behind get their own pull toward us).
    pub fn pull(&self, i: usize) -> f32 {
        self.pull_by(&self.by_road(), i)
    }

    /// [`Sim::pull`] from riders in road order.
    pub fn pull_by(&self, by: &ByRoad, i: usize) -> f32 {
        let Some(ahead) = self.gaps_by(by, i).0 else {
            return 1.0;
        };
        if ahead <= PULL_START {
            return 1.0;
        }
        let t = ((ahead - PULL_START) / (PULL_FULL - PULL_START)).min(1.0);
        1.0 + if self.race { RACE_PULL_MAX } else { PULL_MAX } * t
    }

    /// How strongly rider `i` (mounted, on the ground) is towed by the wake
    /// of a mounted rider on the ground ahead: 0 none … 255 full. Strength
    /// is `side × distance` (full within [`WAKE_CORE`] of their line and
    /// [`WAKE_FULL_FROM`]..[`WAKE_FULL_TO`] behind, fading to nothing at
    /// [`WAKE_HALF_WIDTH`] sideways and at [`WAKE_NEAR`] / [`WAKE_MAX`]);
    /// the best rider ahead counts, wakes don't add up.
    pub fn wake(&self, i: usize) -> u8 {
        self.wake_by(&self.by_road(), i)
    }

    /// [`Sim::wake`] from riders in road order: only those from
    /// [`WAKE_NEAR`] to [`WAKE_MAX`] ahead can tow.
    pub fn wake_by(&self, by: &ByRoad, i: usize) -> u8 {
        let me = &self.riders[i];
        if !me.is_grounded_rider() {
            return 0;
        }
        let mut best = 0.0f32;
        for &j in by.within(me.s, WAKE_NEAR, WAKE_MAX) {
            let o = &self.riders[j];
            if j == i || !o.is_grounded_rider() {
                continue;
            }
            let ds = signed_delta(me.s, o.s);
            let dx = (o.x - me.x).abs();
            let along = if ds <= WAKE_NEAR || ds >= WAKE_MAX {
                0.0
            } else if ds < WAKE_FULL_FROM {
                (ds - WAKE_NEAR) / (WAKE_FULL_FROM - WAKE_NEAR)
            } else if ds <= WAKE_FULL_TO {
                1.0
            } else {
                (WAKE_MAX - ds) / (WAKE_MAX - WAKE_FULL_TO)
            };
            let side = if dx <= WAKE_CORE {
                1.0
            } else if dx >= WAKE_HALF_WIDTH {
                0.0
            } else {
                (WAKE_HALF_WIDTH - dx) / (WAKE_HALF_WIDTH - WAKE_CORE)
            };
            best = best.max(along * side);
        }
        (best * 255.0).round() as u8
    }

    /// In someone's slipstream at all (see [`Sim::wake`]).
    pub fn drafting(&self, i: usize) -> bool {
        self.wake(i) > 0
    }
}
