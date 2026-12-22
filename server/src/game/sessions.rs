//! Players joining, leaving and reconnecting (sessions and the grace period), their
//! queued inputs, and the progress of signed-in players to save.

use std::net::IpAddr;

use gallop_shared::protocol::SessionToken;
use gallop_shared::rider::Input;

use super::{GameServer, Joined, Player, Save, SavedAccount};
use crate::limits::Block;

impl GameServer {
    /// Admits a player. With the token of a rider still in the world (even
    /// one whose old connection hasn't dropped yet), that rider is handed
    /// back. Otherwise a new rider gets `new_token`, unless the world is
    /// full (`None`), and is placed at their saved place among the players
    /// or in a random player's herd (see [`GameServer::join_point`]).
    /// `name` must already be checked ([`gallop_shared::names::clean_name`]);
    /// `account` is the signed-in player's saved state.
    pub fn join(
        &mut self,
        token: Option<SessionToken>,
        new_token: SessionToken,
        name: Option<String>,
        account: Option<SavedAccount>,
    ) -> Option<Joined> {
        let mut dropped = None;
        if let Some(&id) = token.as_ref().and_then(|t| self.sessions.get(t))
            && self.players[&id].account != account.map(|a| a.id)
        {
            // Signed in as someone else since (or signed in or out): that
            // rider's progress belongs to its own account, so it leaves
            // (saving it) and this player gets a fresh rider.
            self.remove(id);
            dropped = Some(id);
        }
        if let Some(&id) = token.as_ref().and_then(|t| self.sessions.get(t)) {
            let p = self.players.get_mut(&id).expect("session without player");
            p.reconnect();
            self.left_places.remove(&id);
            if let Some(saved) = account
                && let Some(i) = self.sim.index_of(id)
            {
                let r = &mut self.sim.riders[i];
                r.set_progress(r.odometer.max(saved.progress_m));
                p.tally = p.tally.max(saved.tally);
            }
            self.set_name(id, name);
            return Some(Joined {
                rider_id: id,
                resumed: true,
                dropped: None,
            });
        }
        if !self.has_space() {
            return None;
        }
        let progress = account.map_or(0.0, |a| a.progress_m.max(0.0));
        let place = account.and_then(|a| a.place);
        let id = match self.join_point(progress, place) {
            Some((s, x, speed)) => {
                let id = self.sim.add_rider_at(s, x);
                let i = self.sim.riders.len() - 1;
                let r = &mut self.sim.riders[i];
                r.respawn(s, x);
                r.set_pace(speed);
                id
            }
            None => self.sim.spawn_rider(),
        };
        if let Some(i) = self.sim.index_of(id) {
            self.sim.riders[i].set_progress(progress);
        }
        self.players.insert(id, Player::new(account, None));
        self.sessions.insert(new_token, id);
        self.set_name(id, name);
        self.balance_bots();
        Some(Joined {
            rider_id: id,
            resumed: false,
            dropped,
        })
    }

    /// Where a player connects from (see [`Player::address`]).
    pub fn set_address(&mut self, id: u32, address: IpAddr) {
        if let Some(p) = self.players.get_mut(&id) {
            p.address = Some(address);
        }
    }

    /// Places held by players from `block`, waiting ones too.
    pub fn places_from(&self, block: Block) -> usize {
        let players = self.players.values();
        players.filter(|p| p.is_from(block)).count()
    }

    /// Of the players from `block` whose connection dropped, the one
    /// waiting longest: for how many ticks, and their id.
    pub fn longest_away(&self, block: Block) -> Option<(u64, u32)> {
        let players = self.players.iter();
        players
            .filter(|(_, p)| p.is_from(block))
            .filter_map(|(&id, p)| Some((self.sim.tick - p.away_since?, id)))
            .max()
    }

    /// The player's connection dropped: their rider slows to a walk and
    /// stays (and can be kicked) for the grace period. A signed-in player's
    /// progress is saved.
    pub fn disconnect(&mut self, id: u32) {
        let place = self.place_of(id);
        if let Some(p) = self.players.get_mut(&id) {
            p.disconnect(self.sim.tick);
            if let Some(place) = place {
                self.left_places.entry(id).or_insert(place);
            }
        }
        // Saved now as well as on removal, so the profile page is right
        // straight after a ride.
        let save = self.players.get(&id).and_then(|p| self.save_for(id, p));
        self.saves.extend(save);
    }

    /// Removes the player and their rider right away (saving a signed-in
    /// player's progress).
    pub fn remove(&mut self, id: u32) {
        let save = self.players.get(&id).and_then(|p| self.save_for(id, p));
        if self.players.remove(&id).is_some() {
            self.saves.extend(save);
            self.sessions.retain(|_, i| *i != id);
            self.left_places.remove(&id);
            self.names.remove(&id);
            self.sim.remove_rider(id);
            self.balance_bots();
        }
    }

    /// Queues a player's input (see [`Player::queue_input`]).
    pub fn queue_input(&mut self, id: u32, seq: u32, input: Input, target: u32) {
        if let Some(p) = self.players.get_mut(&id) {
            p.queue_input(seq, input, target);
        }
    }

    /// Each rider's input for this tick, and the rider each player's kick
    /// went at on their screen: a player's own, or a bot's decision.
    pub(super) fn collect_inputs(&mut self) -> (Vec<Input>, Vec<Option<u32>>) {
        let sim = &self.sim;
        let riders = sim.riders.iter().enumerate();
        riders
            .map(|(i, r)| {
                if let Some(p) = self.players.get_mut(&r.id) {
                    p.next_input(r)
                } else if let Some(bot) = self.bots.get_mut(&r.id) {
                    (bot.think(sim, i), None)
                } else {
                    (Input::default(), None)
                }
            })
            .unzip()
    }

    /// Removes players whose grace period ran out; returns their rider ids.
    pub(super) fn expire_away_players(&mut self) -> Vec<u32> {
        let now = self.sim.tick;
        let expired: Vec<u32> = self
            .players
            .iter()
            .filter(|(_, p)| p.away_since.is_some_and(|t| now >= t + self.grace_ticks))
            .map(|(&id, _)| id)
            .collect();
        for &id in &expired {
            self.remove(id);
        }
        expired
    }

    /// Progress to save now: of players who left since the last call, and
    /// of every signed-in player still here (connected or within the
    /// reconnect grace). Used every `SAVE_PROGRESS_S` and on shutdown.
    pub fn progress_to_save(&mut self) -> Vec<Save> {
        let mut out = std::mem::take(&mut self.saves);
        for (&id, p) in &self.players {
            out.extend(self.save_for(id, p));
        }
        out
    }

    /// What to save for signed-in player `id` now: their progress, tally and the
    /// place they had when their connection dropped (else their place now).
    pub(super) fn save_for(&self, id: u32, p: &Player) -> Option<Save> {
        let account = p.account?;
        let r = self.sim.rider(id)?;
        let left = self.left_places.get(&id).copied();
        Some(Save {
            account,
            progress_m: r.odometer,
            tally: p.tally,
            place: Some(left.or_else(|| self.place_of(id)).unwrap_or(0.0)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::*;

    #[test]
    fn the_place_when_the_connection_dropped_is_saved() {
        let mut g = game(0);
        let a = g
            .join(None, [1; 16], None, Some(acct(1, 0.0)))
            .unwrap()
            .rider_id;
        let b = g
            .join(None, [2; 16], None, Some(acct(2, 0.0)))
            .unwrap()
            .rider_id;
        let c = join(&mut g);
        for (id, s) in [(a, 10_000.0), (b, 9_950.0), (c, 9_900.0)] {
            move_rider(&mut g, id, s);
        }
        let place = |saves: &[Save], account: i64| {
            let save = saves.iter().find(|s| s.account == account);
            save.unwrap().place.unwrap()
        };
        let saves = g.progress_to_save();
        assert_eq!((place(&saves, 1), place(&saves, 2)), (0.0, 0.5));
        // A leaves first; their waiting rider drops to the back…
        g.disconnect(a);
        move_rider(&mut g, a, 9_000.0);
        let saves = g.progress_to_save();
        assert_eq!((place(&saves, 1), place(&saves, 2)), (0.0, 0.0));
        // …but the place they had when they left is what is saved.
        g.remove(a);
        assert_eq!(place(&g.tick().progress, 1), 0.0);
    }

    #[test]
    fn signed_in_progress_is_saved_every_30_s_and_on_leaving() {
        let mut g = game(0);
        let guest = join(&mut g);
        let acct = g
            .join(None, [7; 16], None, Some(acct(42, 1000.0)))
            .unwrap()
            .rider_id;
        let mut saves = Vec::new();
        for _ in 0..g.save_every {
            saves.extend(g.tick().progress);
        }
        assert_eq!(saves.len(), 1, "{saves:?}");
        assert_eq!(saves[0].account, 42);
        assert!(saves[0].progress_m >= 1000.0);
        // The guest's progress is never saved; leaving saves the account's.
        g.remove(guest);
        assert!(g.tick().progress.is_empty());
        g.remove(acct);
        let out = g.tick().progress;
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].account, 42);
    }

    #[test]
    fn a_token_from_another_account_gets_a_fresh_rider() {
        let mut g = game(0);
        let token = [7; 16];
        let a = g
            .join(None, token, None, Some(acct(1, 400_000.0)))
            .unwrap()
            .rider_id;
        g.disconnect(a);
        // Signed in as account 2 now, same tab (same token): account 1's
        // rider leaves with its progress saved to account 1, and account 2
        // starts fresh with its own progress.
        let joined = g
            .join(Some(token), [8; 16], None, Some(acct(2, 5_000.0)))
            .unwrap();
        assert!(!joined.resumed);
        assert_eq!(joined.dropped, Some(a));
        assert!(g.sim.rider(a).is_none());
        let b = joined.rider_id;
        assert_eq!(g.sim.rider(b).unwrap().odometer, 5_000.0);
        let saved = g.tick().progress;
        assert!(
            saved
                .iter()
                .any(|s| (s.account, s.progress_m) == (1, 400_000.0)),
            "{saved:?}"
        );
        assert!(saved.iter().all(|s| s.account == 1));

        // Signed out since: a guest rider, and account 2 keeps its own.
        g.disconnect(b);
        let joined = g.join(Some([8; 16]), [9; 16], None, None).unwrap();
        assert_eq!(joined.dropped, Some(b));
        assert_eq!(g.sim.rider(joined.rider_id).unwrap().odometer, 0.0);
        assert!(g.players[&joined.rider_id].account.is_none());

        // The same account (or a guest again) resumes as before.
        let c = joined.rider_id;
        g.disconnect(c);
        let again = g.join(Some([9; 16]), [10; 16], None, None).unwrap();
        assert_eq!(
            (again.rider_id, again.resumed, again.dropped),
            (c, true, None)
        );
    }

    #[test]
    fn inputs_apply_one_per_tick_and_are_acknowledged() {
        let mut g = game(0);
        let id = join(&mut g);
        let lean = Input {
            steer: 60,
            ..Default::default()
        };
        queue(&mut g, id, 1, lean);
        queue(&mut g, id, 2, lean);
        let s1 = tick(&mut g);
        assert_eq!(snapshot_for(&s1, id).ack_seq, 1);
        let s2 = tick(&mut g);
        assert_eq!(snapshot_for(&s2, id).ack_seq, 2);
        // No new input: the last one is repeated and counted for it.
        let s3 = tick(&mut g);
        let snap = snapshot_for(&s3, id);
        assert_eq!((snap.ack_seq, snap.waiting), (3, -1));
        assert_eq!(g.players[&id].last_input, lean);
    }

    #[test]
    fn input_queue_is_capped_without_losing_presses() {
        let mut g = game(0);
        let id = join(&mut g);
        let press = |buttons| Input {
            buttons,
            ..Default::default()
        };
        queue(&mut g, id, 1, press(Input::KICK));
        queue(&mut g, id, 2, press(Input::JUMP));
        for seq in 3..=(MAX_QUEUED_INPUTS as u32 + 2) {
            queue(&mut g, id, seq, Input::default());
        }
        let p = &g.players[&id];
        assert_eq!(p.queue.len(), MAX_QUEUED_INPUTS);
        assert_eq!(
            p.queue.front().unwrap().1.buttons,
            Input::KICK | Input::JUMP
        );
        assert_eq!(p.queue.front().unwrap().0, 3);
    }

    #[test]
    fn a_kick_names_the_rider_it_went_at_on_screen() {
        let kick_at = |ahead: f64| {
            let mut g = game(0);
            let a = join(&mut g);
            let b = join(&mut g);
            move_rider(&mut g, a, 5_000.0);
            let i = g.sim.index_of(b).unwrap();
            g.sim.riders[i].teleport(5_000.0 + ahead, 1.5);
            let kick = Input {
                buttons: Input::KICK,
                ..Default::default()
            };
            g.queue_input(a, 1, kick, b);
            g.tick();
            !g.sim.rider(b).unwrap().is_mounted()
        };
        // B is 2.2 m behind on the server: out of reach, but beside A on A's
        // screen (within the leeway), so A's kick at B lands.
        assert!(kick_at(-2.2));
        // Ahead there is no leeway: nobody is kicked from behind.
        assert!(!kick_at(2.2));
    }

    #[test]
    fn buttons_are_not_repeated_when_inputs_run_dry() {
        let mut g = game(0);
        let id = join(&mut g);
        queue(
            &mut g,
            id,
            1,
            Input {
                buttons: Input::KICK | Input::JUMP,
                ..Default::default()
            },
        );
        g.tick();
        assert_eq!(g.players[&id].last_input.buttons, 0);
    }

    #[test]
    fn removing_a_player_removes_the_rider() {
        let mut g = game(0);
        let a = join(&mut g);
        let b = join(&mut g);
        g.remove(a);
        assert!(g.sim.rider(a).is_none());
        let snaps = tick(&mut g);
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].0, b);
        assert_eq!(snaps[0].1.players, 1);
    }

    #[test]
    fn world_full_refuses_new_players_but_not_returning_ones() {
        let mut g = GameServer::new(&Config {
            min_players_bots: 0,
            max_players: 2,
            ..Config::default()
        });
        let a = g.join(None, [1; 16], None, None).unwrap().rider_id;
        g.join(None, [2; 16], None, None).unwrap();
        assert_eq!(g.join(None, [3; 16], None, None), None);
        assert_eq!(
            g.join(Some([9; 16]), [3; 16], None, None),
            None,
            "unknown token"
        );
        g.disconnect(a);
        assert_eq!(
            g.join(Some([1; 16]), [4; 16], None, None),
            Some(Joined {
                rider_id: a,
                resumed: true,
                dropped: None
            })
        );
    }

    #[test]
    fn away_rider_walks_straight_and_is_not_sent_snapshots() {
        // (A longer grace: pumping the brake from a trot down to a walk
        // takes a couple of seconds.)
        let mut g = GameServer::new(&Config {
            min_players_bots: 0,
            min_riders_nearby: 0,
            reconnect_grace_s: 5.0,
            ..Config::default()
        });
        let id = join(&mut g);
        let gallop = Input {
            steer: 127,
            ..Default::default()
        };
        queue(&mut g, id, 1, gallop);
        g.tick();
        g.disconnect(id);
        queue(&mut g, id, 2, gallop); // late input from the dead connection
        for _ in 0..60 {
            let out = g.tick();
            assert!(out.snapshots.is_empty());
            assert!(out.expired.is_empty());
        }
        let r = g.sim.rider(id).unwrap();
        assert_eq!(r.gait, Gait::Walk);
        // Late input from the dead connection is ignored.
        assert_eq!(g.players[&id].last_input, Input::default());
    }

    #[test]
    fn reconnect_within_grace_keeps_rider_and_odometer() {
        let mut g = game(0);
        let token = [5; 16];
        let id = g.join(None, token, None, None).unwrap().rider_id;
        for seq in 1..=40 {
            queue(&mut g, id, seq, Input::default());
            g.tick();
        }
        g.disconnect(id);
        let odometer = g.sim.rider(id).unwrap().odometer;
        for _ in 0..10 {
            g.tick();
        }
        let back = g.join(Some(token), [6; 16], None, None).unwrap();
        assert_eq!(
            back,
            Joined {
                rider_id: id,
                resumed: true,
                dropped: None
            }
        );
        assert_eq!(g.welcome(id).session_token, token);
        let snaps = tick(&mut g);
        let snap = snapshot_for(&snaps, id);
        assert!(snap.you.odometer > odometer, "kept walking while away");
        assert_eq!(snap.ack_seq, 0, "new client numbers inputs from 1");
    }

    #[test]
    fn rider_is_removed_when_grace_runs_out() {
        let mut g = game(0);
        let token = [5; 16];
        let id = g.join(None, token, None, None).unwrap().rider_id;
        g.disconnect(id);
        let mut removed = Vec::new();
        for _ in 0..g.grace_ticks {
            removed.extend(g.tick().expired);
        }
        assert!(removed.is_empty(), "still within grace");
        removed.extend(g.tick().expired);
        assert_eq!(removed, vec![id]);
        assert!(g.sim.rider(id).is_none());
        assert_eq!(g.player_count(), 0);
        // The old token now gets a fresh rider.
        let again = g.join(Some(token), [6; 16], None, None).unwrap();
        assert!(!again.resumed);
        assert_ne!(again.rider_id, id);
    }
}
