//! The standings panel (M15 E): who is first, the rider furthest along the
//! road (bots count), and the riders just ahead of and behind one rider.
//! The server sends them with every snapshot (riders beyond the interest
//! radius included); offline they are worked out the same way.

use serde::{Deserialize, Serialize};

use crate::by_road::ByRoad;
use crate::rider::Rider;
use crate::world::signed_delta;

/// Riders listed each way (ahead and behind); phones show fewer of them.
pub const STANDINGS_EACH_WAY: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StandingLine {
    pub id: u32,
    /// Their progress, km.
    pub progress_km: f32,
    /// Road distance from the rider the standings are for, signed (+ ahead,
    /// - behind).
    pub ds: f32,
    pub mounted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Standings {
    /// The rider furthest along the road: the rider themselves when nobody
    /// is ahead. (None only before the first snapshot.)
    pub first: Option<StandingLine>,
    /// The nearest riders ahead on the road, closest first.
    pub ahead: Vec<StandingLine>,
    /// The nearest riders behind, closest first.
    pub behind: Vec<StandingLine>,
}

fn line(r: &Rider, ds: f32) -> StandingLine {
    StandingLine {
        id: r.id,
        progress_km: (r.odometer / 1000.0) as f32,
        ds,
        mounted: r.is_mounted(),
    }
}

/// The standings for rider `i`.
pub fn standings(riders: &[Rider], i: usize) -> Standings {
    standings_by(riders, &ByRoad::new(riders), i)
}

/// [`standings`] from riders in road order: the riders nearest each way and
/// the furthest ahead, without sorting everyone.
pub fn standings_by(riders: &[Rider], by: &ByRoad, i: usize) -> Standings {
    let me = &riders[i];
    let d = |k: usize| signed_delta(me.s, riders[k].s);
    let (behind, ahead) = by.split(me.s);
    let ahead = || ahead.iter().copied().filter(|&k| k != i);
    // Furthest ahead; of riders as far, the highest index.
    let mut first: Option<(f32, usize)> = None;
    for k in ahead().rev() {
        match first {
            Some((f, _)) if d(k) < f => break,
            Some((_, top)) if k < top => {}
            _ => first = Some((d(k), k)),
        }
    }
    Standings {
        first: Some(first.map_or_else(|| line(me, 0.0), |(f, k)| line(&riders[k], f))),
        ahead: nearest(riders, ahead().map(|k| (d(k), k))),
        behind: nearest(riders, behind.iter().rev().map(|&k| (d(k), k))),
    }
}

/// The [`STANDINGS_EACH_WAY`] nearest of `list` (distances never shrinking
/// along it), nearest first; of riders as near, the lower index first.
fn nearest(riders: &[Rider], list: impl Iterator<Item = (f32, usize)>) -> Vec<StandingLine> {
    let mut near: Vec<(f32, usize)> = Vec::new();
    for (d, k) in list {
        // Riders as near as the last one taken may still go before it.
        if near.len() >= STANDINGS_EACH_WAY && near.last().is_some_and(|l| d.abs() > l.0.abs()) {
            break;
        }
        near.push((d, k));
    }
    near.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()).then(a.1.cmp(&b.1)));
    near.truncate(STANDINGS_EACH_WAY);
    near.into_iter().map(|(d, k)| line(&riders[k], d)).collect()
}

/// Seconds to cover `distance` metres at `speed`, or at `top` while slower
/// than `slowest` (braking, fallen), so the numbers don't run off to infinity.
pub fn seconds_away(distance: f32, speed: f32, slowest: f32, top: f32) -> f32 {
    let v = if speed < slowest { top } else { speed };
    distance.abs() / v.max(0.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn riders(at: &[f64]) -> Vec<Rider> {
        at.iter()
            .enumerate()
            .map(|(k, &s)| Rider::new(k as u32 + 1, s, 0.0))
            .collect()
    }

    #[test]
    fn first_on_the_road_and_four_each_way() {
        // Me at 2100 m; riders ahead and behind.
        let mut rs = riders(&[
            2100.0, 2130.0, 2160.0, 2220.0, 2400.0, 2060.0, 1990.0, 1500.0, 1400.0, 1300.0, 2500.0,
        ]);
        rs[0].odometer = 70_000.0; // the most km doesn't make me first
        rs[10].odometer = 50_000.0;
        let st = standings(&rs, 0);
        let first = st.first.unwrap();
        assert_eq!((first.id, first.ds, first.progress_km), (11, 400.0, 50.0));
        let ahead: Vec<(u32, f32)> = st.ahead.iter().map(|l| (l.id, l.ds)).collect();
        assert_eq!(ahead, vec![(2, 30.0), (3, 60.0), (4, 120.0), (5, 300.0)]);
        let behind: Vec<(u32, f32)> = st.behind.iter().map(|l| (l.id, l.ds)).collect();
        assert_eq!(
            behind,
            vec![(6, -40.0), (7, -110.0), (8, -600.0), (9, -700.0)]
        );
    }

    #[test]
    fn first_only_with_nobody_ahead() {
        let rs = riders(&[100.0, 1900.0]);
        let st = standings(&rs, 0);
        assert_eq!((st.first.unwrap().id, st.first.unwrap().ds), (2, 1800.0));
        assert_eq!(st.ahead.len(), 1);
        assert!(st.behind.is_empty());
        let st = standings(&rs, 1);
        assert_eq!((st.first.unwrap().id, st.first.unwrap().ds), (2, 0.0));
        assert!(st.ahead.is_empty());
        assert_eq!(st.behind.len(), 1);
        // Alone.
        assert_eq!(standings(&rs[..1], 0).first.unwrap().id, 1);
    }

    #[test]
    fn seconds_use_your_speed_or_top_speed_when_slow() {
        assert_eq!(seconds_away(220.0, 22.0, 8.5, 22.0), 10.0);
        assert_eq!(seconds_away(-110.0, 11.0, 8.5, 22.0), 10.0);
        assert_eq!(seconds_away(220.0, 2.0, 8.5, 22.0), 10.0);
    }
}
