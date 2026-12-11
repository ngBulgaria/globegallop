//! Helpers shared by the game's tests.

pub(super) use super::*;
pub(super) use gallop_shared::rider::{Gait, Input};
pub(super) use std::collections::BTreeSet;

/// A game topped up to `min_riders`, without company bots (those have
/// their own tests, see `company`).
pub(super) fn game(min_riders: usize) -> GameServer {
    GameServer::new(&Config {
        min_players_bots: min_riders as u32,
        min_riders_nearby: 0,
        max_players: 50,
        reconnect_grace_s: 1.0,
        ..Config::default()
    })
}

/// No minimum, but bots keep each player company.
pub(super) fn company(min_nearby: u32, max_bots: u32) -> GameServer {
    GameServer::new(&Config {
        min_players_bots: 0,
        min_riders_nearby: min_nearby,
        max_bots,
        ..Config::default()
    })
}

pub(super) fn move_rider(g: &mut GameServer, id: u32, s: f64) {
    let i = g.sim.index_of(id).unwrap();
    g.sim.riders[i].teleport(s, 0.0);
}

/// Ticks for a second, so the bot balance runs once.
pub(super) fn tick_a_second(g: &mut GameServer) -> Vec<(u32, Snapshot)> {
    let mut last = Vec::new();
    for _ in 0..g.tick_rate {
        last = tick(g);
    }
    last
}

pub(super) fn acct(id: i64, progress_m: f64) -> SavedAccount {
    SavedAccount {
        id,
        progress_m,
        tally: Tally::default(),
        place: None,
    }
}

/// Queues an input that names no kick target.
pub(super) fn queue(g: &mut GameServer, id: u32, seq: u32, input: Input) {
    g.queue_input(id, seq, input, 0);
}

/// Joins a new player with a token derived from its order.
pub(super) fn join(g: &mut GameServer) -> u32 {
    let token = [g.players.len() as u8 + 1; 16];
    g.join(None, token, None, None).unwrap().rider_id
}

pub(super) fn snapshot_for(snaps: &[(u32, Snapshot)], id: u32) -> &Snapshot {
    &snaps.iter().find(|(p, _)| *p == id).unwrap().1
}

pub(super) fn tick(g: &mut GameServer) -> Vec<(u32, Snapshot)> {
    g.tick().snapshots
}

/// Riders in the herd of rider `id` (the player included).
pub(super) fn herd_size(g: &GameServer, id: u32) -> usize {
    let i = g.sim.index_of(id).unwrap();
    g.sim.herd_of(i).map_or(0, |h| h.len())
}

pub(super) fn set_streak(g: &mut GameServer, id: u32, streak: f64) {
    let i = g.sim.index_of(id).unwrap();
    g.sim.riders[i].streak = streak;
}
