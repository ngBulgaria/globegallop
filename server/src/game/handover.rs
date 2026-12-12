//! The endless road handed to the next server on an update ([`crate::handover`]), and taken
//! back: every rider, players and bots, where they were, with their km and streak.

use gallop_shared::bot::Bot;

use super::{GameServer, Player, SavedAccount};
use crate::handover::{HandedPlayer, HandedRider, Road};

impl GameServer {
    /// The road as it is now, for the next server.
    pub fn hand_over(&self) -> Road {
        let riders = self.sim.riders.iter().filter_map(|r| {
            let player = match self.players.get(&r.id) {
                Some(p) => Some(HandedPlayer {
                    token: self.token_of(r.id)?,
                    name: self.names.get(&r.id).cloned(),
                    account: p.account,
                    tally: p.tally,
                    left_place: self.left_places.get(&r.id).copied(),
                }),
                None if self.bots.contains_key(&r.id) => None,
                None => return None,
            };
            Some(HandedRider {
                id: r.id,
                player,
                s: r.s,
                x: r.x,
                speed: r.horse_speed,
                odometer: r.odometer,
                streak: r.streak,
                unseats: r.unseats,
                held: r.held,
            })
        });
        Road {
            tick: self.sim.tick,
            riders: riders.collect(),
        }
    }

    /// Carries on from the road the server before handed over: its riders come back where they
    /// were, on their horse, under the same ids (moved to the nearest clear spot, as any fresh
    /// horse is, if that is over a bridge's hole or right before rocks or mud); players wait for their connection as after a
    /// drop (the reconnect grace starts now). Call before anyone joins: bots this server made
    /// already make way.
    pub fn take_over(&mut self, road: &Road) {
        for id in self.bots.keys().copied().collect::<Vec<_>>() {
            self.remove_bot(id);
        }
        self.sim.tick = road.tick;
        for h in &road.riders {
            if self.sim.index_of(h.id).is_some() {
                continue; // never twice
            }
            let (s, x) = self.sim.clear_spot(h.s, h.x);
            self.sim.add_rider_as(h.id, s, x);
            let i = self.sim.riders.len() - 1;
            let r = &mut self.sim.riders[i];
            r.respawn(s, x);
            r.set_pace(h.speed.max(0.0));
            r.set_progress(h.odometer);
            r.streak = h.streak;
            r.unseats = h.unseats;
            r.held = h.held;
            let Some(p) = &h.player else {
                self.bots.insert(h.id, Bot::new(self.bot_seed(h.id)));
                continue;
            };
            let account = p.account.map(|id| SavedAccount {
                id,
                progress_m: h.odometer,
                tally: p.tally,
                place: None,
            });
            let mut player = Player::new(account, None);
            player.tally = p.tally;
            player.disconnect(self.sim.tick);
            self.players.insert(h.id, player);
            self.sessions.insert(p.token, h.id);
            if let Some(place) = p.left_place {
                self.left_places.insert(h.id, place);
            }
            if let Some(name) = &p.name {
                self.names.insert(h.id, name.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use crate::game::Tally;
    use crate::handover::{HandedRider, Road};

    #[test]
    fn riders_and_bots_carry_on_in_the_next_server() {
        let mut before = company(5, 30);
        let ada = before
            .join(None, [1; 16], Some("Ada".into()), None)
            .unwrap()
            .rider_id;
        for _ in 0..5 {
            tick_a_second(&mut before);
        }
        let i = before.sim.index_of(ada).unwrap();
        before.sim.riders[i].streak = 321.0;
        before.players.get_mut(&ada).unwrap().tally = Tally {
            unseats: 3,
            falls: 1,
        };
        let was = before.sim.riders[i].clone();
        let bots: Vec<(u32, f64)> = before
            .sim
            .riders
            .iter()
            .filter(|r| before.bots.contains_key(&r.id))
            .map(|r| (r.id, r.s))
            .collect();
        assert!(!bots.is_empty(), "bots keep Ada company");
        let road = before.hand_over();

        let mut after = company(5, 30);
        after.take_over(&road);
        assert_eq!(after.sim.tick, before.sim.tick);
        let r = after.sim.rider(ada).expect("Ada's rider");
        assert_eq!((r.s, r.x), (was.s, was.x));
        assert_eq!(r.odometer, was.odometer);
        assert_eq!(r.streak, 321.0);
        assert!(r.odometer > 50.0, "she rode: {}", r.odometer);
        for (id, s) in &bots {
            let bot = after.sim.rider(*id).expect("the bot");
            assert_eq!(bot.s, *s);
            assert!(after.bots.contains_key(id));
        }
        assert_eq!(after.bot_count(), bots.len(), "no extra bots");

        // She comes back with her token: the same rider, her name and tally.
        let back = after.join(Some([1; 16]), [9; 16], None, None).unwrap();
        assert!(back.resumed);
        assert_eq!(back.rider_id, ada);
        assert_eq!(after.players[&ada].tally.unseats, 3);
        // A newcomer gets an id nobody had.
        let new = after.join(None, [2; 16], None, None).unwrap().rider_id;
        assert!(new > bots.iter().map(|b| b.0).max().unwrap().max(ada));
    }

    #[test]
    fn nobody_comes_back_over_a_bridges_hole() {
        let mut after = game(0);
        let (bridge, d) = after
            .sim
            .world
            .bridge_ahead(0.0, 30_000.0)
            .expect("a broken bridge");
        assert!(d > 0.0);
        let s = bridge.s + bridge.length as f64 / 2.0;
        let x = if bridge.beam_min > -2.0 {
            bridge.beam_min - 2.0
        } else {
            bridge.beam_max + 2.0
        };
        assert!(after.sim.world.gap_at(s, x), "over the hole");
        let road = Road {
            tick: 0,
            riders: vec![HandedRider {
                id: 7,
                s,
                x,
                speed: 10.0,
                ..Default::default()
            }],
        };
        after.take_over(&road);
        let r = after.sim.rider(7).expect("the bot");
        assert!(r.is_mounted());
        assert!(
            after.sim.world.bridge_ahead(r.s, 10.0).is_none(),
            "moved back: {}",
            r.s
        );
        assert!(!after.sim.world.gap_at(r.s, r.x), "not over the hole");
    }

    #[test]
    fn a_player_who_doesnt_come_back_goes_after_the_grace() {
        let mut before = game(0);
        let ada = before.join(None, [1; 16], None, None).unwrap().rider_id;
        tick_a_second(&mut before);
        let mut after = game(0);
        after.take_over(&before.hand_over());
        assert!(after.players[&ada].away_since.is_some(), "waits for her");
        for _ in 0..2 {
            tick_a_second(&mut after); // its grace is a second
        }
        assert!(after.sim.rider(ada).is_none(), "gone after the grace");
    }
}
