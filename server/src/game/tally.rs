//! Each player's lifetime numbers beside their km: how many players they
//! knocked off and how often they fell (M18). Counted from what the sim
//! reports each tick; saved with a signed-in player's progress.

use std::collections::BTreeMap;
use std::net::IpAddr;

use gallop_shared::sim::Event;
use gallop_shared::tuning::UNSEAT_REPEAT_S;

use super::Player;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Tally {
    /// Players knocked off (kick, Fire Rocket, landing on them). Bots don't
    /// count, nor the same player again within [`UNSEAT_REPEAT_S`].
    pub unseats: u32,
    /// Times off the horse, whatever the cause (bots' kicks too).
    pub falls: u32,
}

impl Tally {
    /// The larger of each number (neither ever goes down).
    pub fn max(self, other: Tally) -> Tally {
        Tally {
            unseats: self.unseats.max(other.unseats),
            falls: self.falls.max(other.falls),
        }
    }
}

/// Who a player is for counting knock-offs: the account, so leaving and
/// coming back changes nothing; a guest the address they connect from, as
/// every visit gives them a new rider (guests in one home count as one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Who {
    Account(i64),
    Guest(IpAddr),
    /// A guest whose address isn't known.
    Rider(u32),
}

/// The rider a tick's event took off their horse, if it did. Stumbles and
/// being trampled (already down) are no falls.
fn fallen(event: &Event) -> Option<u32> {
    match *event {
        Event::Unseat { victim, .. } => Some(victim),
        Event::FellOffRoad { rider }
        | Event::FellInGap { rider }
        | Event::HitRock {
            rider,
            thrown: true,
        }
        | Event::HazardHit {
            rider,
            thrown: true,
            ..
        } => Some(rider),
        _ => None,
    }
}

/// When each player's last knock-off of another counted (tick): the same one
/// counts again only after a while, on the endless road and in races alike.
#[derive(Default)]
pub struct UnseatLog {
    /// The endless road's tick, which every road counts by.
    pub(crate) now: u64,
    /// Ticks until the same player counts again.
    wait: u64,
    counted: BTreeMap<(Who, Who), u64>,
}

impl UnseatLog {
    pub fn new(tick_rate: u32) -> Self {
        Self {
            wait: (UNSEAT_REPEAT_S * tick_rate as f32) as u64,
            ..Self::default()
        }
    }

    /// Adds a tick's knock-offs and falls to the players' tallies. A rider
    /// waiting for its player to reconnect doesn't collect falls.
    pub(crate) fn count(&mut self, events: &[Event], players: &mut BTreeMap<u32, Player>) {
        for event in events {
            if let Event::Unseat { by, victim, .. } = *event
                && self.unseat_counts(by, victim, players)
                && let Some(p) = players.get_mut(&by)
            {
                p.tally.unseats += 1;
            }
            if let Some(p) = fallen(event).and_then(|id| players.get_mut(&id))
                && p.away_since.is_none()
            {
                p.tally.falls += 1;
            }
        }
    }

    /// Whether `by` knocking `victim` off counts: both are players, not the
    /// same account twice, and it didn't count for these two lately. If so,
    /// notes it.
    fn unseat_counts(&mut self, by: u32, victim: u32, players: &BTreeMap<u32, Player>) -> bool {
        let who = |id| {
            let p = players.get(&id)?;
            Some(match (p.account, p.address) {
                (Some(account), _) => Who::Account(account),
                (None, Some(address)) => Who::Guest(address),
                (None, None) => Who::Rider(id),
            })
        };
        let (Some(by), Some(victim)) = (who(by), who(victim)) else {
            return false;
        };
        let (now, wait) = (self.now, self.wait);
        self.counted.retain(|_, at| now < *at + wait);
        if by == victim || self.counted.contains_key(&(by, victim)) {
            return false;
        }
        self.counted.insert((by, victim), now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::*;
    use gallop_shared::hazards::HazardKind;
    use gallop_shared::sim::UnseatHow;

    fn unseat(by: u32, victim: u32, how: UnseatHow) -> Event {
        Event::Unseat {
            by,
            victim,
            how,
            points: 50,
            bounty: 0,
        }
    }

    /// Counts events as a tick on the endless road would.
    fn count(g: &mut GameServer, events: &[Event]) {
        g.unseats.now = g.sim.tick;
        g.unseats.count(events, &mut g.players);
    }

    fn tally(g: &GameServer, id: u32) -> (u32, u32) {
        let t = g.players[&id].tally;
        (t.unseats, t.falls)
    }

    #[test]
    fn every_way_to_knock_a_player_off_counts_but_bots_do_not() {
        let mut g = game(4);
        let a = join(&mut g);
        let (b, c, d) = (join(&mut g), join(&mut g), join(&mut g));
        let bot = *g.bots.keys().next().expect("a bot");
        count(
            &mut g,
            &[
                unseat(a, b, UnseatHow::Kick),
                unseat(a, c, UnseatHow::Rocket),
                unseat(a, d, UnseatHow::Landing),
                unseat(a, bot, UnseatHow::Kick),
            ],
        );
        assert_eq!((tally(&g, a), tally(&g, b)), ((3, 0), (0, 1)));
        // A bot's kick is a fall all the same.
        count(&mut g, &[unseat(bot, a, UnseatHow::Kick)]);
        assert_eq!(tally(&g, a), (3, 1));
    }

    #[test]
    fn the_same_player_counts_again_only_after_a_while() {
        let mut g = game(0);
        let a = join(&mut g);
        let token = [50; 16];
        let sign_in = |g: &mut GameServer| {
            g.join(None, token, None, Some(acct(9, 0.0)))
                .unwrap()
                .rider_id
        };
        let b = sign_in(&mut g);
        let wait = (UNSEAT_REPEAT_S * g.tick_rate as f32) as u64;
        let kick = |g: &mut GameServer, by, victim| {
            count(g, &[unseat(by, victim, UnseatHow::Kick)]);
        };
        kick(&mut g, a, b);
        kick(&mut g, a, b);
        // Kicking back counts for the other, also once; every fall counts.
        kick(&mut g, b, a);
        kick(&mut g, b, a);
        assert_eq!((tally(&g, a), tally(&g, b)), ((1, 2), (1, 2)));
        // Leaving and coming back with the same account changes nothing.
        g.remove(b);
        let b = sign_in(&mut g);
        g.sim.tick += wait - 1;
        kick(&mut g, a, b);
        assert_eq!(tally(&g, a).0, 1);
        g.sim.tick += 1;
        kick(&mut g, a, b);
        assert_eq!(tally(&g, a).0, 2);
        // The same account on two devices.
        let other = g
            .join(None, [51; 16], None, Some(acct(9, 0.0)))
            .unwrap()
            .rider_id;
        kick(&mut g, other, b);
        assert_eq!(tally(&g, other).0, 0);
    }

    #[test]
    fn the_same_player_counts_once_over_all_roads() {
        let mut g = game(0);
        let a = g
            .join(None, [1; 16], None, Some(acct(1, 0.0)))
            .unwrap()
            .rider_id;
        let b = g
            .join(None, [2; 16], None, Some(acct(2, 0.0)))
            .unwrap()
            .rider_id;
        count(&mut g, &[unseat(a, b, UnseatHow::Kick)]);
        // The same two in a race, where they have other ids.
        let mut racers = BTreeMap::from([
            (31, Player::new(Some(acct(1, 0.0)), None)),
            (32, Player::new(Some(acct(2, 0.0)), None)),
        ]);
        let kicks = [unseat(31, 32, UnseatHow::Kick)];
        g.unseat_log().count(&kicks, &mut racers);
        assert_eq!((racers[&31].tally.unseats, racers[&32].tally.falls), (0, 1));
    }

    #[test]
    fn a_guest_coming_back_as_a_new_rider_is_the_same_player() {
        let mut g = game(0);
        let home: IpAddr = "203.0.113.5".parse().unwrap();
        let elsewhere: IpAddr = "203.0.113.6".parse().unwrap();
        // Signed in, on the same address as the first guest.
        let a = g
            .join(None, [50; 16], None, Some(acct(9, 0.0)))
            .unwrap()
            .rider_id;
        g.set_address(a, home);
        let guest = |g: &mut GameServer, token: u8, address| {
            let id = g.join(None, [token; 16], None, None).unwrap().rider_id;
            g.set_address(id, address);
            id
        };
        let kick = |g: &mut GameServer, victim| {
            count(g, &[unseat(a, victim, UnseatHow::Kick)]);
            tally(g, a).0
        };
        let b = guest(&mut g, 51, home);
        assert_eq!(kick(&mut g, b), 1);
        g.remove(b);
        let again = guest(&mut g, 52, home);
        assert_ne!(again, b);
        assert_eq!(kick(&mut g, again), 1);
        let other = guest(&mut g, 53, elsewhere);
        assert_eq!(kick(&mut g, other), 2);
    }

    #[test]
    fn falls_count_once_each_and_stumbles_do_not() {
        let mut g = game(0);
        let rider = join(&mut g);
        let hazard = HazardKind::Tree;
        count(
            &mut g,
            &[
                Event::FellOffRoad { rider },
                Event::FellInGap { rider },
                Event::HitRock {
                    rider,
                    thrown: true,
                },
                Event::HazardHit {
                    rider,
                    hazard,
                    thrown: true,
                },
            ],
        );
        assert_eq!(tally(&g, rider), (0, 4));
        count(
            &mut g,
            &[
                Event::HitRock {
                    rider,
                    thrown: false,
                },
                Event::HazardHit {
                    rider,
                    hazard,
                    thrown: false,
                },
                Event::Slipped { rider },
                Event::Trampled { rider, by: 99 },
                Event::Stumbled { rider, by: 99 },
            ],
        );
        assert_eq!(tally(&g, rider), (0, 4));
        // Away: the rider waits for its player, its falls aren't theirs.
        g.disconnect(rider);
        count(&mut g, &[Event::FellOffRoad { rider }]);
        assert_eq!(tally(&g, rider), (0, 4));
    }

    #[test]
    fn a_signed_in_players_tally_carries_on_and_is_saved() {
        let mut g = game(0);
        let before = Tally {
            unseats: 10,
            falls: 20,
        };
        let saved = SavedAccount {
            tally: before,
            ..acct(7, 1_000.0)
        };
        let token = [1; 16];
        let a = g.join(None, token, None, Some(saved)).unwrap().rider_id;
        let guest = g.join(None, [2; 16], None, None).unwrap().rider_id;
        count(&mut g, &[unseat(a, guest, UnseatHow::Kick)]);
        g.disconnect(a);
        let saves = g.tick().progress;
        assert_eq!(saves.len(), 1, "guests are never saved: {saves:?}");
        let after = Tally {
            unseats: 11,
            falls: 20,
        };
        assert_eq!((saves[0].account, saves[0].tally), (7, after));
        // Back in time, with what the account had before that save: kept.
        g.join(Some(token), [3; 16], None, Some(saved)).unwrap();
        assert_eq!(g.players[&a].tally, after);
    }

    /// Through a real tick: a rider sent off the road at full speed falls.
    #[test]
    fn a_tick_counts_what_the_sim_reports() {
        let mut g = game(0);
        let id = join(&mut g);
        let mut seq = 0;
        for _ in 0..200 {
            seq += 1;
            let input = Input {
                steer: 127,
                buttons: 0,
            };
            queue(&mut g, id, seq, input);
            tick(&mut g);
            if tally(&g, id).1 > 0 {
                return;
            }
        }
        panic!("never fell off the road");
    }
}
