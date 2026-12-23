//! What a stopping server leaves for the next one (an update): the riders on the endless road
//! (players and bots), the race rooms between races, and the world's clock. Written as JSON when
//! the server stops ([`crate::game_task`]), read and deleted when the next one starts, so a player
//! who reconnects with their token finds the same rider in the same place, with their km and
//! streak. Not kept: what is going on at that moment (a kick, a jump, a fall, orbs, spells on the
//! road), addresses (only ever in memory) and spectators (they just reconnect).
//!
//! Every field has a default and unknown ones are ignored, so a file from the version before
//! loads; one that doesn't (or is too old, or from another world) is ignored: a fresh start.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use gallop_shared::magic::Spell;
use gallop_shared::protocol::SessionToken;
use gallop_shared::room::RoomSettings;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::game::{SavedAccount, Tally};

/// Older than this, the riders in it have been given up on (the reconnect grace is 30 s).
const MAX_AGE_S: u64 = 120;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Handover {
    /// Unix seconds when it was written.
    pub written_at: u64,
    /// The world it belongs to (`WORLD_SEED`).
    pub world_seed: u32,
    pub road: Road,
    pub rooms: Vec<HandedRoom>,
}

/// The endless road.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Road {
    /// The world's clock (hazards, orbs and luck go by it).
    pub tick: u64,
    pub riders: Vec<HandedRider>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandedRider {
    pub id: u32,
    /// A player's; `None`: a bot.
    pub player: Option<HandedPlayer>,
    /// Where they were and how fast (back on the horse there).
    pub s: f64,
    pub x: f32,
    pub speed: f32,
    pub odometer: f64,
    pub streak: f64,
    pub unseats: u32,
    pub held: Option<Spell>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandedPlayer {
    pub token: SessionToken,
    pub name: Option<String>,
    /// Signed in: their account.
    pub account: Option<i64>,
    pub tally: Tally,
    /// Their place among the players when their connection dropped, if it had.
    pub left_place: Option<f32>,
}

/// A race room, without its race.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandedRoom {
    pub code: String,
    pub settings: RoomSettings,
    pub creator: u32,
    /// Longest here first.
    pub members: Vec<HandedMember>,
    /// Accounts the creator removed (guests are known by their address, which isn't kept).
    pub removed: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandedMember {
    pub id: u32,
    pub token: SessionToken,
    pub name: Option<String>,
    pub account: Option<SavedAccount>,
    pub ready: bool,
    pub sits_out: bool,
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Handover {
    /// Writes it to `path` (a whole file or none: written beside it, then renamed).
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        self.written_at = now_s();
        let json = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        let partial = path.with_extension("partial");
        std::fs::write(&partial, json)?;
        std::fs::rename(&partial, path)
    }

    /// The handover the server before left at `path`, if it is for `world_seed` and recent; the
    /// file is gone afterwards either way, so it is used once at most.
    pub fn take(path: &Path, world_seed: u32) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        if let Err(e) = std::fs::remove_file(path) {
            warn!("handover: could not delete it ({e}): ignored, so it isn't used twice");
            return None;
        }
        let handover: Self = match serde_json::from_slice(&bytes) {
            Ok(h) => h,
            Err(e) => {
                warn!("handover: unreadable ({e}): starting fresh");
                return None;
            }
        };
        let age = now_s().saturating_sub(handover.written_at);
        if age > MAX_AGE_S {
            info!(age_s = age, "handover: too old, starting fresh");
            return None;
        }
        if handover.world_seed != world_seed {
            info!("handover: from another world, starting fresh");
            return None;
        }
        info!(
            riders = handover.road.riders.len(),
            players = handover.players(),
            rooms = handover.rooms.len(),
            age_s = age,
            "handover: carrying on from the server before"
        );
        Some(handover)
    }

    /// Players in it, on the road and in rooms.
    pub fn players(&self) -> usize {
        let road = self.road.riders.iter().filter(|r| r.player.is_some());
        road.count() + self.rooms.iter().map(|r| r.members.len()).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Handover {
        Handover {
            written_at: 0,
            world_seed: 1,
            road: Road {
                tick: 1234,
                riders: vec![
                    HandedRider {
                        id: 3,
                        player: Some(HandedPlayer {
                            token: [7; 16],
                            name: Some("Ada".into()),
                            account: Some(42),
                            tally: Tally {
                                unseats: 2,
                                falls: 1,
                            },
                            left_place: None,
                        }),
                        s: 5000.5,
                        x: -1.25,
                        speed: 21.0,
                        odometer: 123_456.0,
                        streak: 800.0,
                        unseats: 4,
                        held: Some(Spell::Thunder),
                    },
                    HandedRider {
                        id: 4,
                        s: 4990.0,
                        ..HandedRider::default()
                    },
                ],
            },
            rooms: vec![HandedRoom {
                code: "K7QM".into(),
                creator: 1,
                members: vec![HandedMember {
                    id: 1,
                    token: [9; 16],
                    ready: true,
                    ..HandedMember::default()
                }],
                ..HandedRoom::default()
            }],
        }
    }

    fn temp_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gallop-handover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn what_is_saved_is_taken_back_once() {
        let path = temp_file("once.json");
        let mut saved = sample();
        saved.save(&path).unwrap();
        let taken = Handover::take(&path, 1).expect("taken");
        assert_eq!(taken, saved);
        assert_eq!(taken.players(), 2);
        assert!(!path.exists(), "deleted");
        assert_eq!(Handover::take(&path, 1), None, "used once at most");
    }

    #[test]
    fn an_old_one_another_world_or_a_broken_one_is_a_fresh_start() {
        let path = temp_file("refused.json");
        let mut other_world = sample();
        other_world.save(&path).unwrap();
        assert_eq!(Handover::take(&path, 2), None);
        assert!(!path.exists());

        let mut old = sample();
        old.save(&path).unwrap();
        old.written_at -= MAX_AGE_S + 1;
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(Handover::take(&path, 1), None);

        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(Handover::take(&path, 1), None);
        assert!(!path.exists());
    }

    #[test]
    fn a_file_from_another_version_still_loads() {
        // Fields it doesn't know are skipped; ones it misses get their default.
        let json = format!(
            r#"{{"written_at":{},"world_seed":1,"from_the_future":true,
                "road":{{"tick":5,"riders":[{{"id":3,"s":10.0,"held":"Rocket","new_field":[1,2]}}]}}}}"#,
            now_s()
        );
        let path = temp_file("other_version.json");
        std::fs::write(&path, json).unwrap();
        let taken = Handover::take(&path, 1).expect("loads");
        assert_eq!(taken.road.tick, 5);
        assert_eq!(taken.road.riders[0].id, 3);
        assert_eq!(taken.road.riders[0].player, None);
        // The lasso was a rocket before protocol v32.
        assert_eq!(taken.road.riders[0].held, Some(Spell::Lasso));
        assert!(taken.rooms.is_empty());
    }
}
