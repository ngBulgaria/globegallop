//! The authoritative game: one [`Sim`] shared by every connected player,
//! topped up with bots. Pure logic (no I/O), driven by [`crate::game_task`]. Split by job:
//! - `player.rs`: one connected player: queued inputs, what they were told
//!   (races use it too, [`crate::race_run`]);
//! - `sessions.rs`: players joining, leaving, reconnecting, their inputs, progress to save;
//! - `placement.rs`: where a joining or returning player starts;
//! - `bots.rs`: bots keeping players company (and leaving when unseen);
//! - `spectators.rs`: watchers without a rider;
//! - `snapshots.rs`: what each connection is sent every tick (interest, names, standings);
//! - `tally.rs`: each player's knock-offs and falls.
//!
//! This file holds the state, the counts and the tick itself.

use std::collections::BTreeMap;

use gallop_shared::bot::Bot;
pub use gallop_shared::protocol::INTEREST_RADIUS;
use gallop_shared::protocol::{PROTOCOL_VERSION, RiderInfo, SessionToken, Snapshot, Welcome};
use gallop_shared::sim::Sim;
use gallop_shared::world::World;

use crate::config::Config;
pub(crate) use player::Player;
pub(crate) use snapshots::View;
use spectators::Spectator;
pub use tally::{Tally, UnseatLog};

mod bots;
mod handover;
#[cfg(test)]
mod line_tests;
mod placement;
mod player;
mod sessions;
mod snapshots;
mod spectators;
mod tally;
#[cfg(test)]
mod test_util;

/// Inputs buffered per player; older ones are dropped to cap latency.
pub const MAX_QUEUED_INPUTS: usize = 4;

/// A signed-in player's saved state, from their account.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct SavedAccount {
    pub id: i64,
    /// Metres ridden online, ever.
    pub progress_m: f64,
    /// Knock-offs and falls, ever.
    pub tally: Tally,
    /// Place among the players when they last left (0 front .. 1 back).
    pub place: Option<f32>,
}

/// What to save to a signed-in player's account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Save {
    pub account: i64,
    pub progress_m: f64,
    pub tally: Tally,
    /// Place among the players on the endless road (0 front .. 1 back);
    /// `None` from a race: the saved one stays.
    pub place: Option<f32>,
}

/// What one tick produced.
pub struct TickOutput {
    /// A snapshot for every connected player (by rider id).
    pub snapshots: Vec<(u32, Snapshot)>,
    /// A snapshot for every spectator (by connection id).
    pub spectators: Vec<(u64, Snapshot)>,
    /// Riders removed because their player did not come back in time.
    pub expired: Vec<u32>,
    /// Signed-in players' progress, tally and place to save.
    pub progress: Vec<Save>,
}

pub struct GameServer {
    sim: Sim,
    players: BTreeMap<u32, Player>,
    sessions: BTreeMap<SessionToken, u32>,
    /// The place (0 front .. 1 back) players had when their connection
    /// dropped: saved rather than the one their waiting rider drops back to.
    left_places: BTreeMap<u32, f32>,
    /// Display names of players who chose one (bots have none).
    names: BTreeMap<u32, String>,
    /// Spectators by connection id.
    spectators: BTreeMap<u64, Spectator>,
    max_spectators: usize,
    bots: BTreeMap<u32, Bot>,
    world_id: u32,
    world_seed: u32,
    tick_rate: u32,
    /// Bots keep the world at this many riders while few players are online.
    min_riders: usize,
    /// Bots keep every connected player company: this many riders in view.
    min_nearby: usize,
    max_bots: usize,
    max_players: usize,
    /// Players who aren't on this road but count toward `max_players`: those
    /// in race rooms.
    elsewhere: usize,
    grace_ticks: u64,
    /// Which knock-offs counted lately, here and in races.
    unseats: UnseatLog,
    /// Progress and place of players who left, still to be saved.
    saves: Vec<Save>,
    /// Ticks between saves of everyone's progress.
    save_every: u64,
}

/// A player admitted by [`GameServer::join`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joined {
    pub rider_id: u32,
    /// True when a session token brought back an existing rider.
    pub resumed: bool,
    /// A rider removed because the token was for a different account (or
    /// for a guest, or a guest's token came signed in): its connection, if
    /// still open, must be closed.
    pub dropped: Option<u32>,
}

impl GameServer {
    pub fn new(config: &Config) -> Self {
        let world = World::generate(config.world_seed as u64);
        let mut game = Self {
            sim: Sim::new(world, config.world_seed as u64, config.tick_rate),
            players: BTreeMap::new(),
            sessions: BTreeMap::new(),
            left_places: BTreeMap::new(),
            names: BTreeMap::new(),
            spectators: BTreeMap::new(),
            max_spectators: config.max_spectators as usize,
            bots: BTreeMap::new(),
            world_id: 1,
            world_seed: config.world_seed,
            tick_rate: config.tick_rate,
            min_riders: config.min_players_bots as usize,
            min_nearby: config.min_riders_nearby as usize,
            max_bots: config.max_bots as usize,
            max_players: config.max_players as usize,
            elsewhere: 0,
            grace_ticks: config.grace_ticks(),
            unseats: UnseatLog::new(config.tick_rate),
            saves: Vec::new(),
            save_every: (config.save_progress_s.max(1) * config.tick_rate.max(1)) as u64,
        };
        game.balance_bots();
        game
    }

    pub fn welcome(&self, rider_id: u32) -> Welcome {
        Welcome {
            protocol: PROTOCOL_VERSION,
            world_id: self.world_id,
            rider_id,
            session_token: self.token_of(rider_id).unwrap_or_default(),
            world_seed: self.world_seed,
            tick_rate: self.tick_rate,
            name: self.names.get(&rider_id).cloned(),
            spectator: false,
        }
    }

    /// The session token of player `id`.
    fn token_of(&self, id: u32) -> Option<SessionToken> {
        let mut sessions = self.sessions.iter();
        sessions.find(|(_, i)| **i == id).map(|(&t, _)| t)
    }

    /// The knock-offs that counted lately: races (stepped right after this
    /// road) count theirs in the same log.
    pub fn unseat_log(&mut self) -> &mut UnseatLog {
        &mut self.unseats
    }

    /// Players with a rider, including those waiting to reconnect.
    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    pub fn bot_count(&self) -> usize {
        self.bots.len()
    }

    pub fn max_players(&self) -> usize {
        self.max_players
    }

    /// How many players are in race rooms: they count toward the limit.
    pub fn set_elsewhere(&mut self, players: usize) {
        self.elsewhere = players;
    }

    /// Is there room for another player?
    pub fn has_space(&self) -> bool {
        self.players.len() + self.elsewhere < self.max_players
    }

    /// Rider indices of the players (those waiting to reconnect too).
    fn person_indices(&self) -> Vec<usize> {
        self.sim
            .riders
            .iter()
            .enumerate()
            .filter(|(_, r)| self.players.contains_key(&r.id))
            .map(|(i, _)| i)
            .collect()
    }

    /// Ids of players whose connection is open.
    fn connected(&self) -> Vec<u32> {
        self.players
            .iter()
            .filter(|(_, p)| p.away_since.is_none())
            .map(|(&id, _)| id)
            .collect()
    }

    /// A player's snapshot with these names didn't reach the client.
    pub fn not_told(&mut self, id: u32, names: &[RiderInfo]) {
        if let Some(p) = self.players.get_mut(&id) {
            p.not_told(names);
        }
    }

    /// Sets or clears a player's display name; everyone is told again.
    fn set_name(&mut self, id: u32, name: Option<String>) {
        if self.names.get(&id) == name.as_ref() {
            return;
        }
        match name {
            Some(n) => self.names.insert(id, n),
            None => self.names.remove(&id),
        };
        for p in self.players.values_mut() {
            p.told.remove(&id);
        }
        for s in self.spectators.values_mut() {
            s.told.remove(&id);
        }
    }

    /// Everyone in the game, for the watch search (`/riders`): a JSON list of
    /// `{"id", "name", "bot"}` (`name` null: the page makes one up).
    pub fn roster_json(&self) -> String {
        let list: Vec<RiderInfo> = self
            .sim
            .riders
            .iter()
            .map(|r| RiderInfo {
                id: r.id,
                name: self.names.get(&r.id).cloned(),
                bot: self.bots.contains_key(&r.id),
            })
            .collect();
        serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
    }

    /// Runs one tick: snapshots for players and spectators, the players
    /// removed because their reconnect grace ran out, and progress to save.
    pub fn tick(&mut self) -> TickOutput {
        let expired = self.expire_away_players();
        let (inputs, claims) = self.collect_inputs();
        let events = self.sim.step_claimed(&inputs, &claims);
        self.unseats.now = self.sim.tick;
        self.unseats.count(&events, &mut self.players);
        // Once a second: bring bots to lonely players, let unseen ones go.
        if self.sim.tick.is_multiple_of(self.tick_rate.max(1) as u64) {
            self.balance_bots();
        }
        let progress = if self.sim.tick.is_multiple_of(self.save_every) {
            self.progress_to_save()
        } else {
            std::mem::take(&mut self.saves)
        };
        let snapshots = self.build_snapshots(&events);
        TickOutput {
            snapshots: snapshots.players,
            spectators: snapshots.spectators,
            expired,
            progress,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;

    #[test]
    fn the_roster_lists_everyone_with_names_and_bots() {
        let mut g = game(3);
        let ada = g
            .join(None, [1; 16], Some("Ada".into()), None)
            .unwrap()
            .rider_id;
        let anon = g.join(None, [2; 16], None, None).unwrap().rider_id;
        tick_a_second(&mut g);
        let list: Vec<RiderInfo> = serde_json::from_str(&g.roster_json()).unwrap();
        assert_eq!(list.len(), g.sim.riders.len());
        assert!(list.contains(&RiderInfo {
            id: ada,
            name: Some("Ada".into()),
            bot: false
        }));
        assert!(list.contains(&RiderInfo {
            id: anon,
            name: None,
            bot: false
        }));
        assert_eq!(list.iter().filter(|r| r.bot).count(), g.bot_count());
        assert!(g.bot_count() > 0);
    }
}
