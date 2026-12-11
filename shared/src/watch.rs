//! Watching: whom a spectator follows. By default the rider doing best (the
//! highest streak, mounted), switching when someone clearly does better or
//! the one we follow stays down; the spectator can also step through the
//! riders ranked by streak. In a race (M19) the best rider is the one
//! furthest along, and the ranking goes by place. Used by the server for spectator connections
//! and by the offline game. Presentation only: it never changes the game.

use serde::{Deserialize, Serialize};

use crate::rider::Rider;
use crate::sim::Sim;

/// Seconds a followed rider is kept before a better one takes over.
const HOLD_S: f32 = 10.0;
/// Seconds a followed rider may stay unseated before we move on.
const DOWN_S: f32 = 3.0;
/// A rider takes over once their streak beats ours by this factor plus margin.
const BETTER_FACTOR: f64 = 1.2;
const BETTER_MARGIN: f64 = 20.0;

/// A spectator's request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchPick {
    /// Follow whoever does best (the default).
    Best,
    /// The next rider down the streak ranking (wrapping).
    Next,
    /// The next rider up the ranking.
    Prev,
    /// This rider (picked by name in the search). Ignored if they're
    /// not in the game; kept until they leave, falls included.
    Rider(u32),
}

#[derive(Debug, Clone, Default)]
pub struct Watcher {
    /// The rider followed.
    pub target: Option<u32>,
    /// Following the best rider automatically (else the spectator's pick).
    pub auto: bool,
    /// Tick the current target was chosen.
    since: u64,
    /// Tick the target was last seen unseated, while it stays down.
    down_since: Option<u64>,
}

impl Watcher {
    pub fn new() -> Self {
        Self {
            auto: true,
            ..Self::default()
        }
    }

    /// Index of the followed rider in `sim.riders`.
    pub fn index(&self, sim: &Sim) -> Option<usize> {
        self.target.and_then(|id| sim.index_of(id))
    }

    /// Call once per tick: picks a target if there is none (or it left)
    /// and, in auto mode, moves to a clearly better rider.
    pub fn update(&mut self, sim: &Sim) {
        let now = sim.tick;
        let per_s = 1.0 / sim.dt;
        let Some(i) = self.index(sim) else {
            self.auto = true;
            self.set(best(sim), now);
            return;
        };
        if !self.auto {
            return;
        }
        let r = &sim.riders[i];
        if r.is_mounted() {
            self.down_since = None;
        } else {
            let since = *self.down_since.get_or_insert(now);
            if (now - since) as f32 >= DOWN_S * per_s {
                self.set(best(sim), now);
                return;
            }
        }
        if (now - self.since) as f32 >= HOLD_S * per_s
            && let Some(b) = best(sim).and_then(|id| sim.rider(id))
            && b.id != r.id
            && (sim.is_race() || b.streak > r.streak * BETTER_FACTOR + BETTER_MARGIN)
        {
            self.set(Some(b.id), now);
        }
    }

    /// Applies a spectator's request.
    pub fn pick(&mut self, sim: &Sim, pick: WatchPick) {
        let now = sim.tick;
        match pick {
            WatchPick::Best => {
                self.auto = true;
                self.set(best(sim), now);
                return;
            }
            WatchPick::Rider(id) => {
                if sim.index_of(id).is_some() {
                    self.auto = false;
                    self.set(Some(id), now);
                }
                return;
            }
            WatchPick::Next | WatchPick::Prev => {}
        }
        let ranked = ranked(sim);
        if ranked.is_empty() {
            return;
        }
        let at = self
            .target
            .and_then(|t| ranked.iter().position(|&id| id == t))
            .unwrap_or(0);
        let n = ranked.len();
        let next = match pick {
            WatchPick::Next => (at + 1) % n,
            _ => (at + n - 1) % n,
        };
        self.auto = false;
        self.set(Some(ranked[next]), now);
    }

    fn set(&mut self, target: Option<u32>, now: u64) {
        if target != self.target {
            self.target = target;
            self.since = now;
            self.down_since = None;
        }
    }
}

/// Riders by streak (in a race by road position), best first (ties: lower
/// id first).
pub fn ranked(sim: &Sim) -> Vec<u32> {
    let score = |r: &Rider| if sim.is_race() { r.s } else { r.streak };
    let mut list: Vec<(f64, u32)> = sim.riders.iter().map(|r| (score(r), r.id)).collect();
    list.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    list.into_iter().map(|(_, id)| id).collect()
}

/// The mounted rider ranked best (anyone if nobody is mounted).
pub fn best(sim: &Sim) -> Option<u32> {
    let ranked = ranked(sim);
    ranked
        .iter()
        .copied()
        .find(|&id| sim.rider(id).is_some_and(|r| r.is_mounted()))
        .or(ranked.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    fn sim(riders: usize) -> Sim {
        let mut sim = Sim::new(World::generate(3), 3, 20);
        for k in 0..riders {
            sim.add_rider_at(100.0 + k as f64 * 10.0, 0.0);
        }
        sim
    }

    fn set_streak(sim: &mut Sim, id: u32, streak: f64) {
        let i = sim.index_of(id).unwrap();
        sim.riders[i].streak = streak;
    }

    #[test]
    fn a_rider_picked_by_name_is_followed_until_they_leave() {
        let mut s = sim(3);
        set_streak(&mut s, 2, 300.0);
        let mut w = Watcher::new();
        w.update(&s);
        assert_eq!(w.target, Some(2));
        w.pick(&s, WatchPick::Rider(3));
        assert_eq!((w.target, w.auto), (Some(3), false));
        // Falls don't move us on, nor does someone doing much better.
        let i = s.index_of(3).unwrap();
        s.riders[i].knock_off();
        for _ in 0..(20 * 15) {
            s.tick += 1;
            w.update(&s);
        }
        assert_eq!(w.target, Some(3));
        // Someone not in the game: nothing changes.
        w.pick(&s, WatchPick::Rider(99));
        assert_eq!(w.target, Some(3));
        // Once they leave, back to the leader.
        s.remove_rider(3);
        w.update(&s);
        assert_eq!((w.target, w.auto), (Some(2), true));
    }

    #[test]
    fn follows_the_best_mounted_rider() {
        let mut s = sim(3);
        set_streak(&mut s, 1, 50.0);
        set_streak(&mut s, 2, 300.0);
        set_streak(&mut s, 3, 100.0);
        let mut w = Watcher::new();
        w.update(&s);
        assert_eq!(w.target, Some(2));
        let i = s.index_of(2).unwrap();
        s.riders[i].knock_off();
        assert_eq!(best(&s), Some(3), "unseated riders are skipped");
    }

    #[test]
    fn switches_only_after_holding_and_clearly_better() {
        let mut s = sim(2);
        set_streak(&mut s, 1, 100.0);
        set_streak(&mut s, 2, 50.0);
        let mut w = Watcher::new();
        w.update(&s);
        assert_eq!(w.target, Some(1));
        set_streak(&mut s, 2, 1000.0);
        s.tick += 20; // 1 s: too soon
        w.update(&s);
        assert_eq!(w.target, Some(1));
        s.tick += 200; // past the hold time
        w.update(&s);
        assert_eq!(w.target, Some(2));
    }

    #[test]
    fn moves_on_when_the_target_stays_down() {
        let mut s = sim(2);
        set_streak(&mut s, 1, 100.0);
        let mut w = Watcher::new();
        w.update(&s);
        let i = s.index_of(1).unwrap();
        s.riders[i].knock_off();
        s.tick += 20;
        w.update(&s);
        assert_eq!(w.target, Some(1), "a short fall is fine");
        s.tick += 60;
        w.update(&s);
        assert_eq!(w.target, Some(2));
    }

    #[test]
    fn picking_steps_through_the_ranking_and_back_to_auto() {
        let mut s = sim(3);
        set_streak(&mut s, 1, 300.0);
        set_streak(&mut s, 2, 200.0);
        set_streak(&mut s, 3, 100.0);
        let mut w = Watcher::new();
        w.update(&s);
        w.pick(&s, WatchPick::Next);
        assert_eq!((w.target, w.auto), (Some(2), false));
        w.pick(&s, WatchPick::Next);
        w.pick(&s, WatchPick::Next);
        assert_eq!(w.target, Some(1), "wraps around");
        w.pick(&s, WatchPick::Prev);
        assert_eq!(w.target, Some(3));
        // A manual pick is kept even when someone does better.
        set_streak(&mut s, 2, 5000.0);
        s.tick += 1000;
        w.update(&s);
        assert_eq!(w.target, Some(3));
        w.pick(&s, WatchPick::Best);
        assert_eq!((w.target, w.auto), (Some(2), true));
    }

    #[test]
    fn a_departed_target_is_replaced() {
        let mut s = sim(2);
        let mut w = Watcher::new();
        w.pick(&s, WatchPick::Next);
        let gone = w.target.unwrap();
        s.remove_rider(gone);
        w.update(&s);
        assert!(w.target.is_some() && w.target != Some(gone));
        assert!(w.auto);
    }
}
