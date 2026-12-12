//! Riders sorted by road position (M27 B): made once, then asked for the
//! riders near a spot without comparing every pair.
//!
//! The answers are exactly those of looking at every rider: distances are
//! [`signed_delta`] as everywhere, and it only grows with a rider's road
//! position, so the riders in a range of distances are a run of the sorted
//! list, found by binary search.

use crate::rider::Rider;
use crate::world::signed_delta;

/// Rider indices in road order (equal positions: the lower index first).
#[derive(Debug, Clone, Default)]
pub struct ByRoad {
    order: Vec<usize>,
    s: Vec<f64>,
}

impl ByRoad {
    /// The order of `riders` as they stand now; asked later, it still
    /// describes the positions they had then.
    pub fn new(riders: &[Rider]) -> Self {
        let mut order: Vec<usize> = (0..riders.len()).collect();
        order.sort_by(|&a, &b| riders[a].s.total_cmp(&riders[b].s).then(a.cmp(&b)));
        let s = order.iter().map(|&i| riders[i].s).collect();
        Self { order, s }
    }

    /// Where in road order the riders at least `d` from `s` start.
    fn from(&self, s: f64, d: f32) -> usize {
        self.s.partition_point(|&o| signed_delta(s, o) < d)
    }

    /// Where in road order the riders more than `d` from `s` start.
    fn after(&self, s: f64, d: f32) -> usize {
        self.s.partition_point(|&o| signed_delta(s, o) <= d)
    }

    /// The riders whose [`signed_delta`] from `s` is in `from..=to`, in road
    /// order.
    pub fn within(&self, s: f64, from: f32, to: f32) -> &[usize] {
        let start = self.from(s, from);
        &self.order[start..self.after(s, to).max(start)]
    }

    /// The riders behind `s` (a negative [`signed_delta`]) and those at or
    /// ahead of it, both in road order.
    pub fn split(&self, s: f64) -> (&[usize], &[usize]) {
        self.order.split_at(self.from(s, 0.0))
    }

    /// Every rider, in road order.
    pub fn all(&self) -> &[usize] {
        &self.order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riders_in_a_range_are_those_a_full_look_finds() {
        let at = [500.0, 100.0, 300.0, 300.0, 4_000_000.0, 299.5, 0.0];
        let riders: Vec<Rider> = at
            .iter()
            .enumerate()
            .map(|(i, &s)| Rider::new(i as u32, s, 0.0))
            .collect();
        let by = ByRoad::new(&riders);
        assert_eq!(by.all(), &[6, 1, 5, 2, 3, 0, 4]);
        for (s, from, to) in [
            (300.0, -1.0, 1.0),
            (300.0, 0.0, 0.0),
            (300.0, -300.0, 200.0),
            (0.0, -10.0, 1e9),
            (299.9, 0.4, 0.1),
        ] {
            let full: Vec<usize> = by
                .all()
                .iter()
                .copied()
                .filter(|&i| (from..=to).contains(&signed_delta(s, riders[i].s)))
                .collect();
            assert_eq!(by.within(s, from, to), full, "{s} {from}..={to}");
        }
        let (behind, ahead) = by.split(300.0);
        assert_eq!((behind, ahead), (&[6, 1, 5][..], &[2, 3, 0, 4][..]));
    }
}
