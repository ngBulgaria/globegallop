//! Where riders appear: spawn points behind the biggest group, clear spots, joining behind
//! a herd, a fresh horse after a fall, and summoning riders back offline.

use super::{Sim, StampedePhase, stampede_extent, stampede_phase};
use crate::herds::herds;
use crate::magic::EntityKind;
use crate::rider::Rider;
use crate::tuning::*;
use crate::world::signed_delta;

impl Sim {
    /// Picks a spawn spot 20-40 m behind the largest group: the mounted
    /// rider with the most others within [`GROUP_RADIUS`] (ties broken at
    /// random). Falls back to a random spot near the start line.
    pub fn spawn_point(&mut self, exclude: Option<u32>) -> (f64, f32) {
        let x = self.rng.range(-SPAWN_HALF_WIDTH, SPAWN_HALF_WIDTH);
        let company = |me: &Rider| {
            self.riders
                .iter()
                .filter(|o| o.id != me.id && Some(o.id) != exclude)
                .filter(|o| signed_delta(me.s, o.s).abs() < GROUP_RADIUS)
                .count()
        };
        let candidates: Vec<(usize, usize)> = (0..self.riders.len())
            .filter(|&i| self.riders[i].is_mounted() && Some(self.riders[i].id) != exclude)
            .map(|i| (i, company(&self.riders[i])))
            .collect();
        let Some(most) = candidates.iter().map(|&(_, n)| n).max() else {
            let s = self.rng.range(SPAWN_START_MIN, SPAWN_START_MAX) as f64;
            return self.clear_spot(s, x);
        };
        let largest: Vec<usize> = candidates
            .iter()
            .filter(|&&(_, n)| n == most)
            .map(|&(i, _)| i)
            .collect();
        let chosen = largest[self.rng.range_usize(0, largest.len() - 1)];
        let behind = self.rng.range(SPAWN_BEHIND_MIN, SPAWN_BEHIND_MAX);
        self.clear_spot(self.riders[chosen].s - behind as f64, x)
    }

    /// The spot nearest to (`s`, `x`) whose line is free of rocks and mud for
    /// [`SPAWN_CLEAR_AHEAD`] metres and out of the way of a herd of cattle
    /// charging at it within [`SPAWN_HERD_CLEAR`]: another lane if needed, else 10 m
    /// further back (a few times, never behind the start line). Falls back
    /// to the spot asked for.
    pub fn clear_spot(&self, s: f64, x: f32) -> (f64, f32) {
        let s = s.max(0.0);
        let mut lanes: Vec<f32> = (0..=(2.0 * SPAWN_HALF_WIDTH) as i32)
            .map(|k| k as f32 - SPAWN_HALF_WIDTH)
            .collect();
        lanes.sort_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()));
        for back in 0..6 {
            let s = (s - back as f64 * 10.0).max(0.0);
            if self
                .world
                .bridge_ahead(s, SPAWN_CLEAR_AHEAD + 10.0)
                .is_some()
            {
                continue; // not just before or on a broken bridge
            }
            let mut blocked: Vec<(f32, f32)> = self
                .world
                .obstacles_near(s - 1.0, SPAWN_CLEAR_AHEAD + 1.0)
                .iter()
                .map(|o| {
                    let (lo, hi) = o.blocked();
                    (lo - 0.5, hi + 0.5)
                })
                .collect();
            // Nor in the path of a herd charging down the road.
            for e in &self.entities {
                if e.kind == EntityKind::Stampede && stampede_phase(e) == StampedePhase::Running {
                    let (lo, hi, front, back) = stampede_extent(e);
                    let ahead = signed_delta(s, front);
                    if ahead < SPAWN_HERD_CLEAR && signed_delta(s, back) > -1.0 {
                        blocked.push((lo - 0.5, hi + 0.5));
                    }
                }
            }
            let free = |c: f32| blocked.iter().all(|&(lo, hi)| c < lo || c > hi);
            if let Some(&c) = std::iter::once(&x).chain(&lanes).find(|&&c| free(c)) {
                return (s, c);
            }
        }
        (s, x)
    }

    /// A spot 20-40 m behind road position `tail` (the tail of a herd):
    /// where riders join a herd and bots are summoned (always from behind).
    pub fn behind_point(&mut self, tail: f64) -> (f64, f32) {
        let d = self.rng.range(SPAWN_BEHIND_MIN, SPAWN_BEHIND_MAX);
        let x = self.rng.range(-SPAWN_HALF_WIDTH, SPAWN_HALF_WIDTH);
        self.clear_spot(tail - d as f64, x)
    }

    /// Where rider `i` gets a fresh horse after a fall: behind the tail of
    /// the herd they were in (not counting themselves), or behind where they
    /// are if they rode alone, so a fall doesn't move them up or down the
    /// herd. In a race: where they fell (the herd has ridden on meanwhile,
    /// so joining it would move them forward).
    pub fn rejoin_point(&mut self, i: usize) -> (f64, f32) {
        let me_s = self.riders[i].s;
        if self.race {
            let x = self.riders[i].x.clamp(-SPAWN_HALF_WIDTH, SPAWN_HALF_WIDTH);
            return self.clear_spot(me_s, x);
        }
        // The herd of the mate remembered at the fall (it rode on while we
        // were down), else the herd we are in now.
        let mate = match self.herd_mates.remove(&self.riders[i].id) {
            Some(mate) => mate.and_then(|id| self.index_of(id)),
            None => self.herd_mate(i),
        };
        let tail = mate
            .and_then(|k| {
                herds(&self.riders, |m| m != i)
                    .into_iter()
                    .find(|h| h.contains(k))
            })
            .map_or(me_s, |h| h.tail);
        self.behind_point(tail)
    }

    /// Offline: every rider farther than [`HERD_LEASH`] ahead of or behind
    /// rider `keep` (the player) is summoned back, behind the tail of their
    /// herd (bots always come from behind).
    pub fn summon_back(&mut self, keep: usize) {
        for j in 0..self.riders.len() {
            let center = self.riders[keep].s;
            if j == keep || signed_delta(center, self.riders[j].s).abs() <= HERD_LEASH {
                continue;
            }
            let tail = self.herd_of(keep).map_or(center, |h| h.tail);
            let (s, x) = self.behind_point(tail);
            self.riders[j].respawn(s, x);
        }
    }
}
