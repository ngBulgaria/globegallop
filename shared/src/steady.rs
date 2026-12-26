//! Nobody is ever drawn going backwards (M43): the last thing done to the
//! riders before they are drawn online.
//!
//! Where a horse is drawn is a guess: ours is ahead of the server, the others
//! are moved on from their last snapshot. When the guess was too far on (it
//! ran up to another horse, braked, was thrown off, an input came late), the
//! true place is behind the picture. The picture is then never pulled back: it
//! goes on, slower, until the truth has caught up; and it never hops ahead
//! either.
//!
//! Only the picture: the game, the prediction and the kicks' aim don't know.

use std::collections::BTreeMap;

use crate::net::{RESPAWN_DISTANCE, TELEPORT_DISTANCE};
use crate::protocol::RiderView;
use crate::tuning::RUN_SPEED;

/// While a picture is off, it closes in by this share of the way ridden: too far
/// on it rides at 40 % of the speed, too far back at 160 %…
const CLOSE_IN: f64 = 0.6;
/// …and forward by at least this, m/s (a horse standing still).
const CATCH_UP: f64 = 3.0;
/// Not drawn for this long (ms: out of sight, a hidden tab): starts over.
const GONE_MS: f64 = 500.0;

/// How one rider was last drawn.
#[derive(Debug, Clone, Copy)]
struct Shown {
    at: f64,
    mounted: bool,
    /// Where the horse and the rider were drawn, and where they truly were
    /// (as well as we knew).
    horse: f64,
    horse_true: f64,
    rider: f64,
    rider_true: f64,
}

#[derive(Debug, Default)]
pub struct Steady {
    shown: BTreeMap<u32, Shown>,
}

impl Steady {
    /// Rider `id` is somewhere else now (respawned): their picture cuts.
    pub fn cut(&mut self, id: u32) {
        self.shown.remove(&id);
    }

    /// Moves the riders about to be drawn at `now_ms` to where they are shown.
    pub fn apply(&mut self, views: &mut [RiderView], now_ms: f64) {
        for v in views {
            let next = match self.shown.get(&v.id) {
                Some(last) if now_ms - last.at <= GONE_MS => last.next(v, now_ms),
                _ => Shown::at_truth(v, now_ms),
            };
            self.shown.insert(v.id, next);
            (v.s, v.horse_s) = (next.rider, next.horse);
        }
        self.shown.retain(|_, r| now_ms - r.at <= GONE_MS);
    }
}

impl Shown {
    fn at_truth(v: &RiderView, now_ms: f64) -> Self {
        Self {
            at: now_ms,
            mounted: v.mounted,
            horse: v.horse_s,
            horse_true: v.horse_s,
            rider: v.s,
            rider_true: v.s,
        }
    }

    fn next(&self, v: &RiderView, now_ms: f64) -> Self {
        let truth = Self::at_truth(v, now_ms);
        let secs = (now_ms - self.at).max(0.0) / 1000.0;
        // How far the horse truly went since the last frame.
        let went = v.horse_s - self.horse_true;
        let respawned = !self.mounted && v.mounted && went.abs() > RESPAWN_DISTANCE as f64;
        if respawned || (v.horse_s - self.horse).abs() > TELEPORT_DISTANCE as f64 {
            return truth;
        }
        let ridden = v.horse_speed.max(0.0) as f64 * secs;
        let least = self.horse + (1.0 - CLOSE_IN) * went.clamp(0.0, ridden);
        let most = self.horse + (1.0 + CLOSE_IN) * ridden + CATCH_UP * secs;
        let horse = v.horse_s.max(least).min(most);
        let rider = if v.mounted {
            horse
        } else {
            v.s + self.rider_off(v, horse - v.horse_s, secs)
        };
        Self {
            horse,
            rider,
            ..truth
        }
    }

    /// How far from their true place a rider on foot is drawn: as far as when
    /// they came off, then with every step closer to as far as their horse
    /// is, so they get to it.
    fn rider_off(&self, v: &RiderView, horse_off: f64, secs: f64) -> f64 {
        let went = v.s - self.rider_true;
        let put_back = went < -2.0 * RUN_SPEED as f64 * secs;
        if self.mounted || put_back {
            return self.rider - v.s;
        }
        let off = self.rider - self.rider_true;
        let step = CLOSE_IN * went.abs();
        off + (horse_off - off).clamp(-step, step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rider::Rider;

    const FRAME: f64 = 1000.0 / 60.0;

    fn at(s: f64, speed: f32) -> RiderView {
        let mut r = Rider::new(1, s, 0.0);
        r.set_pace(speed);
        RiderView {
            speed,
            horse_speed: speed,
            ..RiderView::from(&r)
        }
    }

    /// Draws one rider from their true views, a frame each; every step.
    fn steps(views: &[RiderView]) -> (Vec<f64>, RiderView) {
        let mut steady = Steady::default();
        let mut drawn = Vec::new();
        for (k, v) in views.iter().enumerate() {
            let mut one = [*v];
            steady.apply(&mut one, k as f64 * FRAME);
            drawn.push(one[0]);
        }
        let steps = drawn.windows(2).map(|w| w[1].horse_s - w[0].horse_s);
        (steps.collect(), drawn[drawn.len() - 1])
    }

    /// Rides `frames` frames at `speed` from `s`.
    fn ride(views: &mut Vec<RiderView>, mut s: f64, speed: f32, frames: u32) -> f64 {
        for _ in 0..frames {
            s += speed as f64 * FRAME / 1000.0;
            views.push(at(s, speed));
        }
        s
    }

    #[test]
    fn a_ride_without_corrections_is_drawn_as_it_is() {
        let mut views = vec![at(100.0, 25.0)];
        let s = ride(&mut views, 100.0, 25.0, 60);
        let s = ride(&mut views, s, 12.0, 60);
        ride(&mut views, s, 0.0, 10);
        let mut steady = Steady::default();
        for (k, v) in views.iter().enumerate() {
            let mut one = [*v];
            steady.apply(&mut one, k as f64 * FRAME);
            assert!((one[0].s - v.s).abs() < 1e-9);
        }
    }

    #[test]
    fn put_back_or_on_the_picture_rides_on_until_it_is_right_again() {
        for off in [-20.0, -12.0, -4.0, -0.5, 0.5, 4.0, 12.0] {
            let mut views = vec![at(100.0, 25.0)];
            let s = ride(&mut views, 100.0, 25.0, 30);
            ride(&mut views, s + off, 25.0, 90);
            let (steps, last) = steps(&views);
            let full = 25.0 * FRAME / 1000.0;
            assert!(steps.iter().all(|&d| d >= 0.0), "{off}: went back");
            assert!(steps.iter().all(|&d| d < 1.8 * full), "{off}: hopped");
            assert!((last.s - views[views.len() - 1].s).abs() < 1e-9, "{off}");
        }
    }

    #[test]
    fn a_horse_that_stops_dead_or_isnt_heard_of_stays_where_it_is_drawn() {
        let mut views = vec![at(100.0, 25.0)];
        let s = ride(&mut views, 100.0, 25.0, 30);
        ride(&mut views, s - 3.0, 0.0, 120);
        assert!((steps(&views).1.s - s).abs() < 1e-9);
        // No news: its speed is known, but it goes nowhere.
        views.truncate(31);
        views.extend([at(s - 3.0, 25.0); 120]);
        assert!((steps(&views).1.s - s).abs() < 1e-9);
    }

    #[test]
    fn a_respawn_cuts() {
        let foot = RiderView {
            mounted: false,
            ..at(100.0, 0.0)
        };
        assert_eq!(steps(&[foot, at(95.0, 10.0)]).1.s, 95.0);
        assert_eq!(steps(&[at(100.0, 25.0), at(60.0, 10.0)]).1.s, 60.0);
        let mut steady = Steady::default();
        steady.apply(&mut [at(100.0, 25.0)], 0.0);
        steady.cut(1);
        let mut one = [at(95.0, 10.0)];
        steady.apply(&mut one, FRAME);
        assert_eq!(one[0].s, 95.0);
    }

    #[test]
    fn thrown_off_nobody_is_pulled_back_and_the_rider_gets_to_the_horse() {
        let mut views = vec![at(100.0, 25.0)];
        let s = ride(&mut views, 100.0, 25.0, 30) - 4.0; // it was 4 m less far
        let foot = |rider: f64, horse: f64| RiderView {
            mounted: false,
            s: rider,
            horse_s: horse,
            ..at(horse, 0.0)
        };
        for k in 0..=120 {
            views.push(foot(s + k as f64 * 0.1, s + 12.0));
        }
        let mut steady = Steady::default();
        let mut last: Option<RiderView> = None;
        for (k, v) in views.iter().enumerate() {
            let mut one = [*v];
            steady.apply(&mut one, k as f64 * FRAME);
            if let Some(last) = last {
                assert!(one[0].s >= last.s && one[0].horse_s >= last.horse_s);
            }
            last = Some(one[0]);
        }
        let last = last.unwrap();
        assert!((last.s - last.horse_s).abs() < 1e-6, "{last:?}");
    }
}
