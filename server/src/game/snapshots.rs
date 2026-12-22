//! What each connection is sent every tick: riders and entities within the interest radius,
//! the events that concern them, names not sent before, standings.

use std::collections::{BTreeMap, BTreeSet};

use gallop_shared::bot::Bot;
use gallop_shared::by_road::ByRoad;
use gallop_shared::protocol::{INTEREST_RADIUS, RiderInfo, RiderView, Snapshot, Standings};
use gallop_shared::race::RaceView;
use gallop_shared::sim::{Event, Sim};
use gallop_shared::standings::standings_by;
use gallop_shared::world::signed_delta;

use super::GameServer;

/// What a tick's snapshots are built from.
pub(crate) struct View<'a> {
    sim: &'a Sim,
    names: &'a BTreeMap<u32, String>,
    bots: &'a BTreeMap<u32, Bot>,
    /// Each rider's view is built once and copied to everyone who sees it.
    views: Vec<RiderView>,
    /// The riders in road order, so each snapshot looks only at those near.
    by_road: ByRoad,
    /// Riders whose horse is somewhere else (seen where either one is).
    apart: Vec<usize>,
    events: &'a [Event],
    players: u16,
    race: Option<&'a RaceView>,
}

impl<'a> View<'a> {
    pub(crate) fn new(
        sim: &'a Sim,
        names: &'a BTreeMap<u32, String>,
        bots: &'a BTreeMap<u32, Bot>,
        events: &'a [Event],
        players: usize,
    ) -> Self {
        Self {
            sim,
            names,
            bots,
            views: sim.riders.iter().map(RiderView::from).collect(),
            by_road: sim.by_road(),
            apart: (0..sim.riders.len())
                .filter(|&i| sim.riders[i].horse_s != sim.riders[i].s)
                .collect(),
            events,
            players: players.min(u16::MAX as usize) as u16,
            race: None,
        }
    }

    /// In a race: everyone in its table is introduced, and there are no
    /// standings beside it.
    pub(crate) fn racing(self, race: &'a RaceView) -> Self {
        Self {
            race: Some(race),
            ..self
        }
    }

    /// The snapshot centred on rider index `i`: everything within the
    /// interest radius. `ack` and `waiting`: see [`Player`](super::player::Player). Names not yet in `told` are added (a spectator
    /// also needs the name of whom they follow).
    pub(crate) fn snapshot(
        &self,
        i: usize,
        (ack, waiting): (u32, i8),
        told: &mut BTreeSet<u32>,
        spectator: bool,
    ) -> Snapshot {
        let sim = self.sim;
        let me = &sim.riders[i];
        let id = me.id;
        let (gap_ahead, gap_behind) = sim.gaps_by(&self.by_road, i);
        let near = |s: f64| signed_delta(me.s, s).abs() <= INTEREST_RADIUS;
        // Riders near, and those whose horse may be; in roster order.
        let mut seen: Vec<usize> = self
            .by_road
            .within(me.s, -INTEREST_RADIUS, INTEREST_RADIUS)
            .iter()
            .chain(&self.apart)
            .copied()
            .collect();
        seen.sort_unstable();
        seen.dedup();
        let riders: Vec<RiderView> = seen
            .into_iter()
            .map(|k| self.views[k])
            .filter(|v| v.id != id && (near(v.s) || near(v.horse_s)))
            .collect();
        let events = self
            .events
            .iter()
            .filter(|e| e.involves(id) || riders.iter().any(|r| e.involves(r.id)))
            .copied()
            .collect();
        let orbs_taken = sim
            .world
            .orbs_near(me.s - INTEREST_RADIUS as f64, 2.0 * INTEREST_RADIUS)
            .into_iter()
            .filter(|o| !sim.orb_available(o.id))
            .map(|o| o.id)
            .collect();
        let entities = sim.entities.iter().filter(|e| near(e.s)).copied().collect();
        let standings = match self.race {
            Some(_) => Standings::default(),
            None => standings_by(&sim.riders, &self.by_road, i),
        };
        let mut names = Vec::new();
        let followed = spectator.then_some(id);
        let listed = standings
            .first
            .iter()
            .chain(&standings.ahead)
            .chain(&standings.behind)
            .map(|l| l.id)
            .chain(self.race.iter().flat_map(|r| &r.lines).map(|l| l.id));
        for rid in followed
            .into_iter()
            .chain(riders.iter().map(|r| r.id))
            .chain(listed)
        {
            if told.insert(rid) {
                names.push(RiderInfo {
                    id: rid,
                    name: self.names.get(&rid).cloned(),
                    bot: self.bots.contains_key(&rid),
                });
            }
        }
        Snapshot {
            tick: sim.tick,
            ack_seq: ack,
            waiting,
            around: sim.surroundings_by(&self.by_road, i),
            you: me.clone(),
            riders,
            events,
            players: self.players,
            gap_ahead,
            gap_behind,
            orbs_taken,
            entities,
            names,
            standings,
            race: None,
        }
    }
}

/// A tick's snapshots, by who gets them.
pub(super) struct Snapshots {
    /// By rider id: every connected player.
    pub(super) players: Vec<(u32, Snapshot)>,
    /// By connection id: every spectator.
    pub(super) spectators: Vec<(u64, Snapshot)>,
}

impl GameServer {
    /// This tick's snapshots: one per connected player and one per
    /// spectator (centred on whom they follow).
    pub(super) fn build_snapshots(&mut self, events: &[Event]) -> Snapshots {
        let players = self.players.len();
        let view = View::new(&self.sim, &self.names, &self.bots, events, players);
        let mut out = Vec::with_capacity(self.players.len());
        for (&id, p) in self
            .players
            .iter_mut()
            .filter(|(_, p)| p.away_since.is_none())
        {
            if let Some(i) = self.sim.index_of(id) {
                out.push((id, view.snapshot(i, (p.ack, p.waiting), &mut p.told, false)));
            }
        }
        let mut watched = Vec::with_capacity(self.spectators.len());
        for (&conn, sp) in &mut self.spectators {
            sp.watcher.update(&self.sim);
            if let Some(i) = sp.watcher.index(&self.sim) {
                watched.push((conn, view.snapshot(i, (0, 0), &mut sp.told, true)));
            }
        }
        Snapshots {
            players: out,
            spectators: watched,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::View;
    use gallop_shared::protocol::{INTEREST_RADIUS, RiderView};
    use gallop_shared::rng::Rng;
    use gallop_shared::world::signed_delta;
    use std::collections::{BTreeMap, BTreeSet};

    /// M27 B: the riders in a snapshot are those a look at every rider
    /// finds (rider or horse within the interest radius), in roster order.
    #[test]
    fn snapshots_hold_the_riders_a_full_look_finds() {
        let mut g = game(0);
        let mut rng = Rng::new(5);
        for k in 0..80 {
            let id = g
                .sim
                .add_rider_at(1_000_000.0 + rng.range(-900.0, 900.0) as f64, 0.0);
            if k % 7 == 0 {
                let r = g.sim.riders.iter_mut().find(|r| r.id == id).unwrap();
                r.knock_off();
                r.horse_s = r.s + rng.range(-600.0, 600.0) as f64;
            }
        }
        let (names, bots) = (BTreeMap::new(), BTreeMap::new());
        let view = View::new(&g.sim, &names, &bots, &[], 0);
        for (i, me) in g.sim.riders.iter().enumerate() {
            let near = |s: f64| signed_delta(me.s, s).abs() <= INTEREST_RADIUS;
            let full: Vec<RiderView> = g
                .sim
                .riders
                .iter()
                .map(RiderView::from)
                .filter(|v| v.id != me.id && (near(v.s) || near(v.horse_s)))
                .collect();
            let snap = view.snapshot(i, (0, 0), &mut BTreeSet::new(), false);
            assert_eq!(snap.riders, full, "rider {i}");
        }
    }

    #[test]
    fn snapshots_carry_standings_and_mark_bots() {
        let mut g = company(5, 30);
        let a = join(&mut g);
        let b = join(&mut g);
        move_rider(&mut g, a, 1000.0);
        move_rider(&mut g, b, 6000.0);
        tick_a_second(&mut g);
        let snaps = tick(&mut g);
        let snap = snapshot_for(&snaps, a);
        // The first rider is b, 5 km up the road, though far out of view.
        let first = snap.standings.first.unwrap();
        assert_eq!(first.id, b);
        assert!((first.ds - 5000.0).abs() < 50.0, "{}", first.ds);
        assert_eq!(snap.standings.behind.len(), 4);
        // Everyone listed or in view was introduced at some point, bots
        // flagged and players not.
        let told = &g.players[&a].told;
        assert!(told.contains(&b));
        for l in snap.standings.ahead.iter().chain(&snap.standings.behind) {
            assert!(told.contains(&l.id));
        }
    }

    #[test]
    fn snapshots_report_gaps_and_surroundings() {
        let mut g = game(0);
        let a = join(&mut g);
        let b = join(&mut g);
        move_rider(&mut g, a, 1000.0);
        move_rider(&mut g, b, 1700.0);
        let snaps = tick(&mut g);
        let snap = snapshot_for(&snaps, a);
        assert!(snap.riders.is_empty());
        let ahead = snap.gap_ahead.unwrap();
        assert!((ahead - 700.0).abs() < 2.0, "{ahead}");
        // The only other rider is ahead: nobody behind.
        assert!(snap.gap_behind.is_none());
        // Alone with a big gap ahead: pulled toward them.
        assert!(snap.around.pull > 1.0);
    }

    #[test]
    fn taken_orbs_and_vines_are_sent_only_within_view() {
        use gallop_shared::magic::{Entity, EntityKind};
        let mut g = game(0);
        let a = join(&mut g);
        let b = join(&mut g);
        // Rider a just before an orb in its lane; b far away.
        let orb = g.sim.world.orbs_near(3000.0, 1000.0)[0];
        move_rider(&mut g, a, orb.s - 0.5);
        let i = g.sim.index_of(a).unwrap();
        g.sim.riders[i].x = orb.x;
        move_rider(&mut g, b, orb.s + 1000.0);
        g.sim.entities.push(Entity {
            id: 1,
            kind: EntityKind::Vine,
            s: orb.s - 20.0,
            x: 0.0,
            ttl: 10.0,
            owner: b,
        });
        let snaps = tick(&mut g);
        let sa = snapshot_for(&snaps, a);
        assert!(sa.you.held.is_some());
        assert_eq!(sa.orbs_taken, vec![orb.id]);
        // (Hazards near either rider may have gone off too: count vines.)
        let vines = |es: &[Entity]| es.iter().filter(|e| e.kind == EntityKind::Vine).count();
        assert_eq!(vines(&sa.entities), 1);
        let sb = snapshot_for(&snaps, b);
        assert!(sb.orbs_taken.is_empty() && vines(&sb.entities) == 0);
    }

    #[test]
    fn interest_radius_limits_who_is_sent() {
        let mut g = game(0);
        let a = join(&mut g);
        let b = join(&mut g);
        // Put b 300 m ahead of a, far down the road.
        let ia = g.sim.index_of(a).unwrap();
        let ib = g.sim.index_of(b).unwrap();
        g.sim.riders[ia].s = 7_000_000.0;
        g.sim.riders[ib].s = 7_000_300.0;
        let snaps = tick(&mut g);
        assert!(snapshot_for(&snaps, a).riders.is_empty());
        // Close: visible.
        g.sim.riders[ib].s = 7_000_150.0;
        let snaps = tick(&mut g);
        assert_eq!(snapshot_for(&snaps, a).riders.len(), 1);
        assert_eq!(snapshot_for(&snaps, b).riders[0].id, a);
    }

    #[test]
    fn names_are_sent_once_per_connection() {
        let mut g = game(2);
        let ada = g
            .join(None, [1; 16], Some("Ada".into()), None)
            .unwrap()
            .rider_id;
        let bob = g.join(None, [2; 16], None, None).unwrap().rider_id;
        move_rider(&mut g, ada, 500.0);
        move_rider(&mut g, bob, 510.0);
        assert_eq!(g.welcome(ada).name.as_deref(), Some("Ada"));
        assert_eq!(g.welcome(bob).name, None);

        let snaps = tick(&mut g);
        let names = |snaps: &[(u32, Snapshot)], id| snapshot_for(snaps, id).names.clone();
        let to_bob = names(&snaps, bob);
        assert!(to_bob.contains(&RiderInfo {
            id: ada,
            name: Some("Ada".into()),
            bot: false
        }));
        // Bots are flagged, players never.
        for info in &to_bob {
            assert_eq!(info.bot, g.bots.contains_key(&info.id), "{info:?}");
        }
        assert!(to_bob.iter().any(|i| i.bot));
        assert!(
            !names(&snaps, ada)
                .iter()
                .any(|i| i.name.is_some() && i.id != ada)
        );
        assert!(names(&tick(&mut g), bob).is_empty(), "only once");

        // Bob reconnects: his new client knows nothing, so he is told again.
        g.disconnect(bob);
        g.join(Some([2; 16]), [9; 16], None, None).unwrap();
        assert!(names(&tick(&mut g), bob).iter().any(|i| i.id == ada));

        // Ada comes back with a new name: everyone hears it.
        g.disconnect(ada);
        g.join(Some([1; 16]), [9; 16], Some("Ada L".into()), None)
            .unwrap();
        let again = names(&tick(&mut g), bob);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].name.as_deref(), Some("Ada L"));
    }
}
