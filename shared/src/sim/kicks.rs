//! Kicks: where they aim, whom they hit (and what the server takes from a player's claim),
//! and knocking a rider off with points, bounty and the kick boost.

use super::{Event, Sim, UnseatHow, claim};
use crate::rider::Input;
use crate::tuning::*;
use crate::world::signed_delta;

/// Is a rider `ds` metres ahead and `dx` to the right inside the side-kick
/// reach on `side` (-1 left, +1 right)? Only riders beside you or a little
/// behind: at most [`SIDE_KICK_BEHIND`] behind and [`SIDE_KICK_AHEAD`] ahead,
/// and out of your line. A Thunder Kick reaches twice as far sideways (not
/// along).
pub fn in_kick_reach(ds: f32, dx: f32, side: f32, thunder: bool) -> bool {
    let scale = if thunder { THUNDER_REACH } else { 1.0 };
    (-SIDE_KICK_BEHIND..=SIDE_KICK_AHEAD).contains(&ds)
        && (SIDE_KICK_MIN..=SIDE_KICK_MAX * scale).contains(&(dx * side))
}

/// Which side a kick by a rider at (`s`, `x`) goes, given the positions of
/// the riders it could hit: the side with a rider in reach; both sides →
/// the closer rider; a tie or nobody → the steering side, and with no
/// steering, toward the road centre. Shared by the sim and client prediction.
pub fn kick_aim(
    s: f64,
    x: f32,
    steer: f32,
    thunder: bool,
    targets: impl IntoIterator<Item = (f64, f32)>,
) -> f32 {
    let (mut left, mut right) = (f32::INFINITY, f32::INFINITY);
    for (ts, tx) in targets {
        let ds = signed_delta(s, ts);
        let dx = tx - x;
        let d2 = ds * ds + dx * dx;
        if in_kick_reach(ds, dx, 1.0, thunder) {
            right = right.min(d2);
        } else if in_kick_reach(ds, dx, -1.0, thunder) {
            left = left.min(d2);
        }
    }
    if left < right {
        -1.0
    } else if right < left {
        1.0
    } else if steer != 0.0 {
        steer.signum()
    } else if x > 0.0 {
        -1.0
    } else {
        1.0
    }
}

impl Sim {
    /// Rider `i` knocks rider `j` off: points and the bounty go to `i`. A
    /// shield stops it (and pops), unless `thunder` breaks it.
    pub(super) fn unseat(
        &mut self,
        i: usize,
        j: usize,
        how: UnseatHow,
        thunder: bool,
        events: &mut Vec<Event>,
    ) {
        let (rider, by) = (self.riders[j].id, self.riders[i].id);
        if self.riders[j].pop_shield() {
            if !thunder {
                events.push(Event::ShieldBlocked { rider, by });
                return;
            }
            events.push(Event::ShieldBroken { rider, by });
        }
        let bounty = (self.riders[j].streak * BOUNTY_FRACTION).floor();
        if thunder {
            self.riders[j].thunder_knock_off();
        } else {
            self.riders[j].knock_off();
        }
        let victim = self.riders[j].id;
        let by = &mut self.riders[i];
        by.score_unseat(UNSEAT_POINTS + bounty);
        if how == UnseatHow::Kick {
            let power = if thunder {
                2.0 * KICK_BOOST
            } else {
                KICK_BOOST
            };
            by.give_boost(power, KICK_BOOST_TIME);
        }
        events.push(Event::Unseat {
            by: by.id,
            victim,
            how,
            points: UNSEAT_POINTS as u32,
            bounty: bounty as u32,
        });
    }

    /// Which side a kick by rider `i` would go right now (see [`kick_aim`]).
    pub fn kick_aim(&self, i: usize, steer: f32) -> f32 {
        let me = &self.riders[i];
        let targets = self
            .riders
            .iter()
            .enumerate()
            .filter(|&(j, o)| j != i && o.is_grounded_rider())
            .map(|(_, o)| (o.s, o.x));
        kick_aim(me.s, me.x, steer, me.thunder, targets)
    }

    /// The rider (index) that a kick by rider `i` toward `side` would hit
    /// right now, if any: the closest mounted rider on the ground in reach
    /// (of a Thunder Kick when `thunder`).
    pub fn kick_target(&self, i: usize, side: f32, thunder: bool) -> Option<usize> {
        let me = &self.riders[i];
        self.closest(i, |ds, dx| in_kick_reach(ds, dx, side, thunder))
            .filter(|_| me.is_mounted())
    }

    /// The rider a player kicked at on their screen (`claim`, a rider id),
    /// if the server takes it: a mounted rider on the ground, other than
    /// the kicker, within the kick's reach plus [`KICK_LEEWAY`] behind and
    /// sideways (ahead no more than [`SIDE_KICK_AHEAD`], and still out of the
    /// kicker's line). Returns their index and side.
    pub(super) fn claimed_target(
        &self,
        i: usize,
        claim: Option<u32>,
        thunder: bool,
    ) -> Option<(usize, f32)> {
        let j = self.index_of(claim?)?;
        let (me, other) = (&self.riders[i], &self.riders[j]);
        if j == i || !me.is_mounted() || !other.is_grounded_rider() {
            return None;
        }
        let scale = if thunder { THUNDER_REACH } else { 1.0 };
        let ds = signed_delta(me.s, other.s);
        let dx = other.x - me.x;
        let near = (-(SIDE_KICK_BEHIND + KICK_LEEWAY)..=SIDE_KICK_AHEAD).contains(&ds)
            && (SIDE_KICK_MIN / 2.0..=SIDE_KICK_MAX * scale + KICK_LEEWAY).contains(&dx.abs());
        near.then_some((j, dx.signum()))
    }

    /// The closest other mounted rider on the ground for which
    /// `zone(ds, dx)` holds (offsets from rider `i`).
    pub(super) fn closest(&self, i: usize, zone: impl Fn(f32, f32) -> bool) -> Option<usize> {
        let me = &self.riders[i];
        let mut best: Option<(usize, f32)> = None;
        for (j, other) in self.riders.iter().enumerate() {
            if j == i || !other.is_grounded_rider() {
                continue;
            }
            let ds = signed_delta(me.s, other.s);
            let dx = other.x - me.x;
            let d2 = ds * ds + dx * dx;
            if zone(ds, dx) && best.is_none_or(|(_, b)| d2 < b) {
                best = Some((j, d2));
            }
        }
        best.map(|(j, _)| j)
    }

    /// Phase 1: the side each kick pressed this tick goes (toward the rider
    /// claimed, if the server takes the claim); riders not starting a kick
    /// keep their side.
    pub(super) fn kick_aims(&self, inputs: &[Input], claims: &[Option<u32>]) -> Vec<f32> {
        (0..self.riders.len())
            .map(|i| {
                if inputs[i].pressed(Input::KICK) {
                    let thunder = self.riders[i].thunder;
                    match self.claimed_target(i, claim(claims, i), thunder) {
                        Some((_, side)) => side,
                        None => self.kick_aim(i, inputs[i].steer()),
                    }
                } else {
                    self.riders[i].kick_side
                }
            })
            .collect()
    }

    /// Phase 3: kicks that land this tick knock their target off. Riders in
    /// the air are out of reach.
    pub(super) fn resolve_kicks(
        &mut self,
        kickers: &[usize],
        claims: &[Option<u32>],
        events: &mut Vec<Event>,
    ) {
        for &i in kickers {
            let r = &self.riders[i];
            let thunder = r.kick_thunder;
            let claimed = self
                .claimed_target(i, claim(claims, i), thunder)
                .filter(|&(_, side)| side == r.kick_side)
                .map(|(j, _)| j);
            if let Some(j) = claimed.or_else(|| self.kick_target(i, r.kick_side, thunder)) {
                self.unseat(i, j, UnseatHow::Kick, thunder, events);
            }
        }
    }

    /// Phase 4: coming down from a jump on top of a rider unseats them.
    pub(super) fn resolve_landings(&mut self, jumpers: &[usize], events: &mut Vec<Event>) {
        for &i in jumpers {
            if !self.riders[i].is_mounted() {
                continue;
            }
            let stomped = self.closest(i, |ds, dx| {
                ds.abs() <= STOMP_REACH && dx.abs() <= STOMP_HALF_WIDTH
            });
            if let Some(j) = stomped {
                self.unseat(i, j, UnseatHow::Landing, false, events);
            }
        }
    }
}
