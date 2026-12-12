//! Bots keeping players company in their herd, within the limits, and leaving once nobody
//! can see them.

use super::GameServer;
use gallop_shared::bot::Bot;
use gallop_shared::herds::{herds, person_herds};
use gallop_shared::protocol::INTEREST_RADIUS;
use gallop_shared::tuning::{HERD_MAX, SPECTATOR_HERD};
use gallop_shared::world::signed_delta;

impl GameServer {
    pub(super) fn add_bot(&mut self, at: Option<(f64, f32)>) {
        let id = match at {
            Some((s, x)) => {
                let id = self.sim.add_rider_at(s, x);
                let i = self.sim.riders.len() - 1;
                self.sim.riders[i].respawn(s, x);
                id
            }
            None => self.sim.spawn_rider(),
        };
        self.bots.insert(id, Bot::new(self.bot_seed(id)));
    }

    /// Bot `id`'s seed: its skill and temper come from it, so a bot handed
    /// over to the next server rides as before.
    pub(super) fn bot_seed(&self, id: u32) -> u64 {
        (self.world_seed as u64) << 32 | id as u64
    }

    pub(super) fn remove_bot(&mut self, id: u32) {
        self.bots.remove(&id);
        self.sim.remove_rider(id);
    }

    /// Keeps the bots riding with people (M15 E herds), within `max_bots`:
    /// 1. no players: no bots, but `min_riders` and a herd of
    ///    [`SPECTATOR_HERD`] while someone watches;
    /// 2. a bot not in a herd with a player (it rode too far ahead, or fell
    ///    too far behind) leaves once nobody can see it;
    /// 3. every herd with a player gets `min_nearby` riders: bots are
    ///    summoned 20-40 m behind its tail (never ahead); above
    ///    [`HERD_MAX`], bots in it that nobody can see leave;
    /// 4. players + bots stay at least `min_riders` (behind the rearmost herd).
    ///
    /// Bots anyone can see (players around themselves, spectators around
    /// whom they follow) never vanish.
    pub(super) fn balance_bots(&mut self) {
        if self.players.is_empty() {
            let watched = if self.spectators.is_empty() {
                0
            } else {
                SPECTATOR_HERD
            };
            let want = watched.max(self.min_riders).min(self.max_bots);
            while self.bots.len() < want {
                self.add_bot(None);
            }
            while self.bots.len() > want {
                let Some(bot) = self.unseen_bots().into_iter().next() else {
                    break;
                };
                self.remove_bot(bot);
            }
            return;
        }

        let persons = self.person_indices();
        let unseen = self.unseen_bots();
        let strays: Vec<u32> = herds(&self.sim.riders, |_| true)
            .iter()
            .filter(|h| !h.members.iter().any(|m| persons.contains(m)))
            .flat_map(|h| h.members.iter().map(|&m| self.sim.riders[m].id))
            .filter(|id| unseen.contains(id))
            .collect();
        for id in strays {
            self.remove_bot(id);
        }

        if self.min_nearby > 0 {
            let persons = self.person_indices();
            let ordered = person_herds(&self.sim.riders, &persons);
            let unseen = self.unseen_bots();
            let mut extra = Vec::new();
            let mut summon = Vec::new();
            for h in &ordered {
                for _ in h.len()..self.min_nearby {
                    summon.push(h.tail);
                }
                let bots: Vec<u32> = h
                    .members
                    .iter()
                    .map(|&m| self.sim.riders[m].id)
                    .filter(|id| unseen.contains(id))
                    .collect();
                extra.extend(bots.into_iter().take(h.len().saturating_sub(HERD_MAX)));
            }
            for id in extra {
                self.remove_bot(id);
            }
            for tail in summon {
                if self.bots.len() >= self.max_bots {
                    break;
                }
                let at = self.sim.behind_point(tail);
                self.add_bot(Some(at));
            }
        }

        let min_bots = self
            .min_riders
            .saturating_sub(self.players.len())
            .min(self.max_bots);
        while self.bots.len() < min_bots {
            let persons = self.person_indices();
            let rear = person_herds(&self.sim.riders, &persons)
                .last()
                .map(|h| h.tail);
            let at = rear.map(|tail| self.sim.behind_point(tail));
            self.add_bot(at);
        }
    }

    /// Bots nobody can see (players see around themselves, spectators
    /// around whom they follow), farthest from everyone first.
    pub(super) fn unseen_bots(&self) -> Vec<u32> {
        let followed = self.spectators.values().filter_map(|sp| sp.watcher.target);
        let watchers: Vec<f64> = self
            .connected()
            .into_iter()
            .chain(followed)
            .filter_map(|id| self.sim.rider(id))
            .map(|r| r.s)
            .collect();
        let mut far: Vec<(f32, u32)> = self
            .bots
            .keys()
            .filter_map(|&id| self.sim.rider(id))
            .map(|r| {
                let d = watchers
                    .iter()
                    .map(|&w| signed_delta(w, r.s).abs())
                    .fold(f32::INFINITY, f32::min);
                (d, r.id)
            })
            .filter(|&(d, _)| d > INTEREST_RADIUS)
            .collect();
        far.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        far.into_iter().map(|(_, id)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::*;

    #[test]
    fn bots_fill_an_empty_world_to_the_minimum() {
        let g = game(5);
        assert_eq!((g.player_count(), g.bot_count()), (0, 5));
        assert_eq!(g.sim.riders.len(), 5);
    }

    #[test]
    fn players_take_the_place_of_bots_out_of_view() {
        let mut g = game(5);
        let players: Vec<u32> = (0..3).map(|_| join(&mut g)).collect();
        // Players ride somewhere else, away from every bot: the bots can go.
        let far = g.sim.rider(players[0]).unwrap().s + 10_000.0;
        for (k, &id) in players.iter().enumerate() {
            move_rider(&mut g, id, far + k as f64 * 5.0);
        }
        tick_a_second(&mut g);
        assert_eq!((g.player_count(), g.bot_count()), (3, 2));
        assert_eq!(g.sim.riders.len(), 5);
    }

    #[test]
    fn bots_in_view_are_not_removed() {
        let mut g = game(3);
        let id = join(&mut g);
        // Everyone in one spot: the player sees all three bots.
        let s = g.sim.rider(id).unwrap().s;
        let bots: Vec<u32> = g.bots.keys().copied().collect();
        for (k, b) in bots.into_iter().enumerate() {
            move_rider(&mut g, b, s + 10.0 + k as f64 * 5.0);
        }
        join(&mut g);
        join(&mut g);
        tick_a_second(&mut g);
        // Three players means no bots are needed, but these are in view.
        assert_eq!(g.bot_count(), 3);
    }

    #[test]
    fn a_lonely_player_gets_a_herd_summoned_from_behind() {
        let mut g = company(5, 30);
        let id = join(&mut g);
        assert_eq!(g.bot_count(), 4);
        assert_eq!(herd_size(&g, id), 5);
        let me = g.sim.rider(id).unwrap().s;
        for o in g.sim.riders.iter().filter(|o| o.id != id) {
            let behind = signed_delta(o.s, me);
            assert!((19.0..=91.0).contains(&behind), "bot {behind} m behind");
        }
    }

    #[test]
    fn bots_left_behind_go_and_new_ones_come_from_behind() {
        let mut g = company(5, 30);
        let id = join(&mut g);
        let old: Vec<u32> = g.bots.keys().copied().collect();
        let s = g.sim.rider(id).unwrap().s;
        move_rider(&mut g, id, s + 5000.0);
        tick_a_second(&mut g);
        // The old herd is out of sight and rides with nobody: gone; a new
        // one was summoned behind the player.
        assert!(old.iter().all(|b| !g.bots.contains_key(b)));
        assert_eq!(herd_size(&g, id), 5);
        let me = g.sim.rider(id).unwrap().s;
        assert!(
            g.sim
                .riders
                .iter()
                .filter(|o| o.id != id)
                .all(|o| signed_delta(o.s, me) > 0.0)
        );
    }

    #[test]
    fn a_bot_far_ahead_leaves_and_a_full_herd_sheds_unseen_bots() {
        let mut g = company(5, 30);
        let id = join(&mut g);
        let runaway = *g.bots.keys().next().unwrap();
        let s = g.sim.rider(id).unwrap().s;
        move_rider(&mut g, runaway, s + 2500.0);
        tick_a_second(&mut g);
        assert!(
            !g.bots.contains_key(&runaway),
            "the runaway bot was removed"
        );
        assert_eq!(herd_size(&g, id), 5);

        // A herd of 14 stretched over 1.3 km: the bots out of the player's
        // sight leave until 10 are left; those in view stay.
        let mut g = company(5, 30);
        let id = join(&mut g);
        let s = 5000.0;
        move_rider(&mut g, id, s);
        tick_a_second(&mut g); // the first herd, left behind, goes
        for k in 0..13 {
            g.add_bot(Some((s - 20.0 - k as f64 * 95.0, 0.0)));
        }
        tick_a_second(&mut g);
        assert_eq!(herd_size(&g, id), HERD_MAX);
        assert_eq!(g.bot_count(), HERD_MAX - 1);
    }

    #[test]
    fn no_players_no_bots_but_a_herd_for_spectators() {
        let mut g = company(5, 30);
        assert_eq!(g.bot_count(), 0);
        let id = join(&mut g);
        g.remove(id);
        tick_a_second(&mut g);
        assert_eq!(g.bot_count(), 0);
        g.watch(1).unwrap();
        tick_a_second(&mut g);
        assert_eq!(g.bot_count(), SPECTATOR_HERD);
    }

    #[test]
    fn company_bots_stay_within_max_bots() {
        let mut g = company(5, 4);
        let a = join(&mut g);
        let b = join(&mut g);
        move_rider(&mut g, a, 0.0);
        move_rider(&mut g, b, 10_000.0);
        tick_a_second(&mut g);
        assert_eq!(g.bot_count(), 4);
    }

    #[test]
    fn a_followed_bot_is_never_moved_or_removed() {
        // Plenty of bots, no players: unseen bots beyond the spectators'
        // herd go.
        let mut g = game(10);
        tick_a_second(&mut g);
        let ids: Vec<u32> = g.bots.keys().copied().collect();
        for (k, &id) in ids.iter().enumerate() {
            move_rider(&mut g, id, 1000.0 + k as f64 * 1000.0);
        }
        let bot = ids[0];
        set_streak(&mut g, bot, 1000.0);
        g.watch(5).unwrap();
        g.min_riders = 0;
        tick_a_second(&mut g);
        tick_a_second(&mut g);
        assert!(g.sim.rider(bot).is_some(), "the followed bot stays");
        assert_eq!(
            g.bot_count(),
            SPECTATOR_HERD,
            "unwatched bots far away left"
        );
    }
}
