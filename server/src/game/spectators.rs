//! Spectators: connections without a rider that follow someone.

use std::collections::BTreeSet;

use gallop_shared::protocol::{RiderInfo, Welcome};
use gallop_shared::watch::{WatchPick, Watcher};

use super::GameServer;

/// A spectator connection: follows a rider, has none of its own.
pub(super) struct Spectator {
    pub(super) watcher: Watcher,
    /// Riders whose names this connection has been sent.
    pub(super) told: BTreeSet<u32>,
}

impl GameServer {
    pub fn spectator_count(&self) -> usize {
        self.spectators.len()
    }

    /// Admits a spectator on connection `conn`, unless there are too many.
    pub fn watch(&mut self, conn: u64) -> Option<Welcome> {
        if self.spectators.len() >= self.max_spectators {
            return None;
        }
        let mut watcher = Watcher::new();
        watcher.update(&self.sim);
        let told = BTreeSet::new();
        self.spectators.insert(conn, Spectator { watcher, told });
        Some(Welcome {
            rider_id: 0,
            session_token: [0; 16],
            name: None,
            spectator: true,
            ..self.welcome(0)
        })
    }

    /// A spectator picks whom to follow.
    pub fn watch_pick(&mut self, conn: u64, pick: WatchPick) {
        if let Some(sp) = self.spectators.get_mut(&conn) {
            sp.watcher.pick(&self.sim, pick);
        }
    }

    /// A spectator's snapshot with these names didn't reach the client:
    /// tell them again.
    pub fn spectator_not_told(&mut self, conn: u64, names: &[RiderInfo]) {
        if let Some(sp) = self.spectators.get_mut(&conn) {
            for info in names {
                sp.told.remove(&info.id);
            }
        }
    }

    pub fn unwatch(&mut self, conn: u64) {
        self.spectators.remove(&conn);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::*;

    #[test]
    fn spectators_hear_about_a_name_change() {
        let mut g = game(0);
        let ada = g
            .join(None, [1; 16], Some("Ada".into()), None)
            .unwrap()
            .rider_id;
        g.watch(5).unwrap();
        let told = |g: &mut GameServer| g.tick().spectators[0].1.names.clone();
        assert!(told(&mut g).iter().any(|i| i.id == ada));
        g.disconnect(ada);
        g.join(Some([1; 16]), [2; 16], Some("Ada L".into()), None)
            .unwrap();
        let again = told(&mut g);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].name.as_deref(), Some("Ada L"));
    }

    #[test]
    fn names_in_a_snapshot_that_was_skipped_are_told_again() {
        let mut g = game(3);
        let ada = g
            .join(None, [1; 16], Some("Ada".into()), None)
            .unwrap()
            .rider_id;
        g.watch(5).unwrap();
        let out = g.tick();
        let to_ada = snapshot_for(&out.snapshots, ada).names.clone();
        let to_spectator = out.spectators[0].1.names.clone();
        assert!(!to_ada.is_empty() && !to_spectator.is_empty());
        // Neither got it: the same names come with the next.
        g.not_told(ada, &to_ada);
        g.spectator_not_told(5, &to_spectator);
        let out = g.tick();
        assert_eq!(snapshot_for(&out.snapshots, ada).names, to_ada);
        assert_eq!(out.spectators[0].1.names, to_spectator);
        // Those got through: told once.
        let out = g.tick();
        assert!(snapshot_for(&out.snapshots, ada).names.is_empty());
        assert!(out.spectators[0].1.names.is_empty());
    }

    #[test]
    fn spectators_follow_the_best_rider_without_a_rider_of_their_own() {
        let mut g = game(4);
        let ada = g
            .join(None, [1; 16], Some("Ada".into()), None)
            .unwrap()
            .rider_id;
        set_streak(&mut g, ada, 500.0);
        let riders = g.sim.riders.len();
        let welcome = g.watch(77).unwrap();
        assert!(welcome.spectator);
        assert_eq!(welcome.rider_id, 0);
        assert_eq!(g.sim.riders.len(), riders, "no rider for a spectator");
        assert_eq!(g.player_count(), 1);

        let out = g.tick();
        let (conn, snap) = &out.spectators[0];
        assert_eq!(*conn, 77);
        assert_eq!(snap.you.id, ada);
        assert!(snap.riders.iter().all(|r| r.id != ada));
        // The followed rider's name comes along (once), first.
        assert_eq!(snap.names[0].id, ada);
        assert_eq!(snap.names[0].name.as_deref(), Some("Ada"));
        assert!(g.tick().spectators[0].1.names.is_empty());

        g.watch_pick(77, WatchPick::Next);
        assert_ne!(g.tick().spectators[0].1.you.id, ada);
        // Picked by name in the search.
        g.watch_pick(77, WatchPick::Rider(ada));
        assert_eq!(g.tick().spectators[0].1.you.id, ada);
        g.unwatch(77);
        assert!(g.tick().spectators.is_empty());
        assert_eq!(g.spectator_count(), 0);
    }

    #[test]
    fn spectators_are_capped() {
        let mut g = GameServer::new(&Config {
            max_spectators: 1,
            ..Config::default()
        });
        assert!(g.watch(1).is_some());
        assert!(g.watch(2).is_none());
        g.unwatch(1);
        assert!(g.watch(2).is_some());
    }
}
