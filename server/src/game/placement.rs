//! Where a joining or returning player starts: at their saved place among the players, in
//! a random player's herd, or (with nobody on) at their own km.

use super::GameServer;
use gallop_shared::herds::herds;
use gallop_shared::rider::Rider;
use gallop_shared::rng::Rng;
use gallop_shared::tuning::TROT_SPEED;
use gallop_shared::world::signed_delta;

/// A player coming back to their saved place joins this far behind the
/// player now just ahead of that place (or ahead of the first person, when
/// it is the front), metres; closer when the next player is nearer.
const PLACE_GAP: f32 = 4.0;

/// `persons` (rider indices) from the frontmost on the road to the rearmost.
fn by_road_position(riders: &[Rider], persons: &[usize]) -> Vec<usize> {
    let mut order = persons.to_vec();
    order.sort_by(|&a, &b| riders[b].s.total_cmp(&riders[a].s).then(a.cmp(&b)));
    order
}

impl GameServer {
    /// Where a new player starts (road position, lane, speed). With
    /// players on: a saved `place` (signed in, 0 front .. 1 back) puts them
    /// at that share of the players now, by road position (see
    /// [`GameServer::place_point`]); without one (a guest, or a new
    /// account) they join a random player's herd, 20-40 m behind its tail,
    /// trotting. With no players on, a signed-in player starts as far down
    /// the endless road as they have ridden in all; `None` for a guest
    /// then (behind any group, else near the start line).
    pub(super) fn join_point(
        &mut self,
        progress: f64,
        place: Option<f32>,
    ) -> Option<(f64, f32, f32)> {
        let persons = self.person_indices();
        if persons.is_empty() {
            return (progress > 0.0).then(|| {
                let (s, x) = self.sim.clear_spot(progress, 0.0);
                (s, x, TROT_SPEED)
            });
        }
        if let Some(share) = place {
            return Some(self.place_point(&persons, share));
        }
        // A random player (busy herds come up more often), then their herd.
        let mut rng =
            Rng::new((self.world_seed as u64) << 32 ^ self.sim.tick ^ (persons.len() as u64) << 48);
        let pick = persons[rng.range_usize(0, persons.len() - 1)];
        let tail = herds(&self.sim.riders, |_| true)
            .into_iter()
            .find(|h| h.contains(pick))
            .map_or(self.sim.riders[pick].s, |h| h.tail);
        let (s, x) = self.sim.behind_point(tail);
        Some((s, x, TROT_SPEED))
    }

    /// The spot for a player coming back at `share` (0 front .. 1 back) of
    /// the players `persons`: with n players on they become number
    /// round(share × n) + 1, just behind the player now one place ahead
    /// (ahead of the first person for the front), in another lane, at that
    /// player's pace so they don't drop straight back.
    pub(super) fn place_point(&self, persons: &[usize], share: f32) -> (f64, f32, f32) {
        let riders = &self.sim.riders;
        let order = by_road_position(riders, persons);
        let n = order.len();
        let k = ((share.clamp(0.0, 1.0) * n as f32).round() as usize).min(n);
        let (s, near) = if k == 0 {
            let first = &riders[order[0]];
            (first.s + PLACE_GAP as f64, first)
        } else {
            let ahead = &riders[order[k - 1]];
            let gap = order
                .get(k)
                .map_or(f32::INFINITY, |&j| signed_delta(riders[j].s, ahead.s));
            (ahead.s - PLACE_GAP.min(gap / 2.0) as f64, ahead)
        };
        let x = if near.x > 0.0 {
            near.x - 2.0
        } else {
            near.x + 2.0
        };
        let speed = if near.is_mounted() {
            near.speed.max(TROT_SPEED)
        } else {
            TROT_SPEED
        };
        let (s, x) = self.sim.clear_spot(s, x);
        (s, x, speed)
    }

    /// A player's place among all players on the road (those waiting to
    /// reconnect too) as a share: 0 the frontmost, 1 the rearmost, 0 alone.
    pub(super) fn place_of(&self, id: u32) -> Option<f32> {
        let persons = self.person_indices();
        let order = by_road_position(&self.sim.riders, &persons);
        let i = self.sim.index_of(id)?;
        let k = order.iter().position(|&j| j == i)?;
        Some(if order.len() > 1 {
            k as f32 / (order.len() - 1) as f32
        } else {
            0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::*;

    #[test]
    fn guests_join_a_random_players_herd() {
        let mut g = company(5, 30);
        // Three players in three herds, at 5000, 3500 and 2000 m.
        let tails = [5000.0, 3500.0, 2000.0];
        for &s in &tails {
            let id = join(&mut g);
            move_rider(&mut g, id, s);
        }
        tick_a_second(&mut g);
        let mut herds_joined = BTreeSet::new();
        for token in 10..18 {
            let id = g.join(None, [token; 16], None, None).unwrap().rider_id;
            let r = g.sim.rider(id).unwrap();
            assert_eq!(r.odometer, 0.0);
            // 20-40 m behind the tail of one of the herds (bots trail
            // behind each, so their tails can be further back).
            let herd = tails
                .iter()
                .position(|&t| (0.0..400.0).contains(&signed_delta(r.s, t)))
                .unwrap_or_else(|| panic!("joined at {}", r.s));
            herds_joined.insert(herd);
            tick(&mut g);
        }
        assert!(herds_joined.len() >= 2, "{herds_joined:?}");
    }

    #[test]
    fn signed_in_players_come_back_at_their_share_of_the_players() {
        let mut g = game(0);
        // Ten players 50 m apart, galloping, the first at 20 km.
        for k in 0..10 {
            let id = join(&mut g);
            move_rider(&mut g, id, 20_000.0 - k as f64 * 50.0);
            let i = g.sim.index_of(id).unwrap();
            g.sim.riders[i].speed = 20.0;
        }
        let come_back = |g: &mut GameServer, place: f32| {
            let saved = SavedAccount {
                id: 1,
                progress_m: 5_000.0,
                tally: Tally::default(),
                place: Some(place),
            };
            let id = g.join(None, [99; 16], None, Some(saved)).unwrap().rider_id;
            let order = by_road_position(&g.sim.riders, &g.person_indices());
            let rank = order
                .iter()
                .position(|&i| g.sim.riders[i].id == id)
                .unwrap();
            let r = g.sim.rider(id).unwrap();
            let got = (rank + 1, r.speed, r.odometer);
            g.remove(id);
            got
        };
        // 1st stays 1st (ahead of the first person), last stays last.
        assert_eq!(come_back(&mut g, 0.0), (1, 20.0, 5_000.0));
        assert_eq!(come_back(&mut g, 1.0).0, 11);
        // 20th of 100 (19/99 of the way back): 3rd of the 11 now.
        assert_eq!(come_back(&mut g, 19.0 / 99.0).0, 3);
        // Half way back: 6th of 11, at the pace of the 5th.
        assert_eq!(come_back(&mut g, 0.5), (6, 20.0, 5_000.0));
    }

    #[test]
    fn with_nobody_on_a_signed_in_player_starts_at_their_own_km() {
        // M16 D: 1,000 km ridden, nobody online: they start 1,000 km down
        // the endless road, and a herd is summoned behind them there.
        let mut g = company(5, 30);
        let id = g
            .join(None, [3; 16], None, Some(acct(1, 1_000_000.0)))
            .unwrap()
            .rider_id;
        let r = g.sim.rider(id).unwrap();
        assert!((r.s - 1_000_000.0).abs() <= 60.0, "{}", r.s);
        assert_eq!(r.odometer, 1_000_000.0);
        assert_eq!(herd_size(&g, id), 5);
        // A guest with nobody on starts near the start line.
        let mut g = company(5, 30);
        let id = join(&mut g);
        assert!(g.sim.rider(id).unwrap().s < 1000.0);
    }

    #[test]
    fn new_player_joins_behind_a_group_and_sees_them() {
        let mut g = game(6);
        for _ in 0..20 {
            g.tick();
        }
        let id = join(&mut g);
        let snaps = tick(&mut g);
        let snap = snapshot_for(&snaps, id);
        assert_eq!(snap.you.id, id);
        assert!(!snap.riders.is_empty(), "nobody in view after joining");
        assert!(snap.riders.iter().all(|r| r.id != id));
    }
}
