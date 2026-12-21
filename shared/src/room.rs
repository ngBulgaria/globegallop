//! Race rooms (M19 B): what a room looks like on the wire, its settings and
//! its code. Who may do what is decided by the server (`server/src/rooms.rs`).

use serde::{Deserialize, Serialize};

use crate::bot::BotLevel;
use crate::race::RaceRules;
use crate::tuning::RACE_RIDERS_MAX;
use crate::world::CHUNK_LENGTH;

/// Letters and digits in a race's code.
pub const CODE_LEN: usize = 4;
/// What codes are made of: nothing easily mistaken for another (0/O, 1/I/L,
/// 2/Z, 5/S, 8/B), and no vowels, so no code spells a word.
pub const CODE_CHARS: &[u8; 22] = b"CDFGHJKMNPQRTVWXY34679";

/// The code somebody typed as rooms are known by (capitals, no spaces or
/// dashes), or `None` if it can't be one.
pub fn clean_code(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let valid = code.len() == CODE_LEN && code.bytes().all(|b| CODE_CHARS.contains(&b));
    valid.then_some(code)
}

/// What the room's creator picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSettings {
    pub laps: u32,
    pub lap_km: u32,
    /// Bots wanted; players go first (see [`RoomView::bots_riding`]).
    pub bots: u32,
    pub bot_level: BotLevel,
    /// Not in the list of open races: joined by code or link only.
    pub private: bool,
}

impl Default for RoomSettings {
    fn default() -> Self {
        Self {
            laps: 3,
            lap_km: 3,
            bots: 5,
            bot_level: BotLevel::Medium,
            private: false,
        }
    }
}

impl RoomSettings {
    /// The race these settings make.
    pub fn rules(&self) -> RaceRules {
        RaceRules::new(self.laps, self.lap_km)
    }

    /// The nearest settings allowed.
    pub fn cleaned(self) -> Self {
        let rules = self.rules();
        Self {
            laps: rules.laps,
            lap_km: (rules.lap_chunks as f64 * CHUNK_LENGTH / 1000.0) as u32,
            bots: self.bots.min(RACE_RIDERS_MAX as u32 - 1),
            bot_level: self.bot_level,
            private: self.private,
        }
    }

    /// Is it the same race (whoever may join it)?
    pub fn same_race(&self, other: &Self) -> bool {
        Self {
            private: other.private,
            ..*self
        } == *other
    }
}

/// What somebody in a room does. The server ignores what they may not do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomAction {
    /// "Ready" (true) or "Wait for me": riding in the next race.
    Ready(bool),
    /// "Spectate" (true): watching the races instead of riding, the one on
    /// now too. False: riding again.
    SitOut(bool),
    /// Creator only: another race. Everyone is back on "Wait for me".
    Settings(RoomSettings),
    /// Creator only: sends a member (by id) away.
    Remove(u32),
    /// Creator only, once everyone else is ready.
    Start,
    /// Out of the race, back to the room: not finished yet, they won't.
    QuitRace,
    Leave,
}

/// One player in a room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberView {
    pub id: u32,
    /// Display name (none: the client makes one up from the id).
    pub name: Option<String>,
    /// "Ready"; the creator says it by pressing Start.
    pub ready: bool,
    /// They chose to spectate: no race waits for them, they ride in none.
    pub sits_out: bool,
    /// Their connection dropped; they have a while to come back.
    pub away: bool,
    /// Still in the race: riding, watching or looking at its results.
    pub racing: bool,
    /// In the race now, but only watching it.
    pub spectating: bool,
}

/// A room as everyone in it sees it, sent again whenever it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomView {
    pub code: String,
    /// The member who picks the settings and starts.
    pub creator: u32,
    pub settings: RoomSettings,
    /// Longest here first.
    pub members: Vec<MemberView>,
    /// The race on now, if there is one.
    pub racing: Option<Racing>,
    /// The server is about to update: no race starts until it is back.
    pub updating: bool,
    /// The featured race (M30 A), which the server runs: no creator, no Ready;
    /// it starts on time.
    pub featured: Option<FeaturedView>,
}

/// What a room that is a featured race adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeaturedView {
    pub race_id: u64,
    /// When it starts (the countdown's start), ms since 1970 (UTC).
    pub starts_at_ms: u64,
}

/// How far a room's race is, for those waiting for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Racing {
    /// Laps the leader has ridden.
    pub laps_done: u32,
    pub laps: u32,
}

impl RoomView {
    /// Those who ride in the next race.
    fn riders(&self) -> impl Iterator<Item = &MemberView> {
        self.members.iter().filter(|m| !m.sits_out)
    }

    /// Does somebody ride, is every rider but the creator here and ready, no
    /// race on, and no update coming? (Never: the featured race starts on time.)
    pub fn can_start(&self) -> bool {
        self.featured.is_none()
            && self.racing.is_none()
            && !self.updating
            && self.riders().next().is_some()
            && (self.riders()).all(|m| m.id == self.creator || (m.ready && !m.away))
    }

    /// Bots that will ride: they make room for players.
    pub fn bots_riding(&self) -> u32 {
        let free = RACE_RIDERS_MAX.saturating_sub(self.riders().count());
        self.settings.bots.min(free as u32)
    }
}

/// Why somebody isn't in a room, or no longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoRoom {
    /// No race has that code (any more).
    NoSuchRace,
    RaceFull,
    /// A private race that is on: its code lets in only before the start.
    Started,
    /// The server has as many rooms as it takes.
    TooManyRaces,
    /// Too many wrong codes or new rooms from this address: wait a while.
    TooManyTries,
    /// The creator removed them.
    Removed,
    /// Nobody touched the room for a long time.
    Idle,
    /// The featured race is over and its room closed (M30 A).
    Over,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_read_as_people_type_them() {
        assert_eq!(clean_code(" k7-qm "), Some("K7QM".into()));
        for bad in ["", "K7Q", "K7QMM", "K0QM", "K7QÄ", "KIQM"] {
            assert_eq!(clean_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn settings_stay_within_the_rules() {
        let d = RoomSettings::default();
        assert_eq!(d.cleaned(), d);
        let wild = RoomSettings {
            laps: 99,
            lap_km: 12,
            bots: 400,
            bot_level: BotLevel::Hard,
            private: true,
        };
        // 60 km at most: laps give way. One place is the creator's.
        assert_eq!(
            wild.cleaned(),
            RoomSettings {
                laps: 5,
                lap_km: 12,
                bots: 11,
                bot_level: BotLevel::Hard,
                private: true
            }
        );
        let open = RoomSettings {
            private: false,
            ..wild
        };
        assert!(open.same_race(&wild));
        assert!(!RoomSettings { bots: 2, ..wild }.same_race(&wild));
    }

    #[test]
    fn start_waits_for_everyone_and_bots_make_room() {
        let member = |id, ready, away| MemberView {
            id,
            name: None,
            ready,
            away,
            sits_out: false,
            racing: false,
            spectating: false,
        };
        let mut room = RoomView {
            code: "K7QM".into(),
            creator: 1,
            settings: RoomSettings::default(),
            members: vec![member(1, false, false)],
            racing: None,
            updating: false,
            featured: None,
        };
        assert!(room.can_start(), "alone against bots");
        room.updating = true;
        assert!(!room.can_start(), "the server is about to update");
        room.updating = false;
        room.racing = Some(Racing {
            laps_done: 1,
            laps: 3,
        });
        assert!(!room.can_start(), "one race at a time");
        room.racing = None;
        room.members.push(member(2, false, false));
        assert!(!room.can_start());
        room.members[1].ready = true;
        assert!(room.can_start());
        room.members[1].away = true;
        assert!(!room.can_start());
        assert_eq!(room.bots_riding(), 5);
        room.members
            .extend((3..=10).map(|id| member(id, true, false)));
        assert_eq!(room.bots_riding(), 2);
        // Spectators leave their place to a bot, and nobody waits for them.
        room.members[1].sits_out = true;
        assert!(room.can_start());
        assert_eq!(room.bots_riding(), 3);
        for m in &mut room.members {
            m.sits_out = true;
        }
        assert!(!room.can_start(), "nobody rides");
        room.members[0].sits_out = false;
        assert!(room.can_start());
        room.featured = Some(FeaturedView {
            race_id: 1,
            starts_at_ms: 0,
        });
        assert!(!room.can_start(), "the featured race starts on time");
    }
}
