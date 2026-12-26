//! Race rooms (M19): who is in which race, its settings, who is ready, and
//! the race itself once it runs ([`crate::race_run`]).
//! Pure logic, beside [`crate::game::GameServer`] in the game task
//! ([`crate::game_task`]). Rooms live in memory; an update hands those
//! between races over to the next server ([`crate::handover`]): while it
//! waits for the races on to end, none starts.
//!
//! A room has a code. The member who made it is its creator: they pick the
//! settings, may remove members and start once everyone else is ready. When
//! they go, whoever has been there longest takes over; an empty room closes.
//! A member whose connection drops has the reconnect grace to come back
//! (with their token), in the race too; after that they are out of both.
//!
//! One race at a time. Whoever joins meanwhile spectates it and can ride in
//! the next one (a private race lets nobody new in until it is over); a racer goes back to the room when they like. What signed-in
//! players rode is saved to their account.
//!
//! The featured race (M30 A, [`crate::featured`]) has a room of its own, which
//! the server opens once the field is fixed: no creator, no Ready. Those with
//! a seat ride, everyone else watches; it starts on time whoever is there,
//! with the stable's horses in every other place, and closes once its
//! results have been up for a while.

use std::collections::BTreeMap;
use std::net::IpAddr;

use gallop_shared::bot::BotLevel;
use gallop_shared::protocol::{
    Mode, NoRoom, RoomAction, RoomView, RoomWelcome, ServerMsg, SessionToken, WatchPick,
};
use gallop_shared::rider::Input;
use gallop_shared::room::{
    CODE_CHARS, CODE_LEN, FeaturedView, MemberView, Racing, RoomSettings, clean_code,
};
use gallop_shared::tuning::{FEATURED_HORSES, RACE_RIDERS_MAX};
use serde_json::json;

use crate::config::Config;
use crate::featured::FeaturedRace;
use crate::game::{Save, SavedAccount, UnseatLog};
use crate::handover::{HandedMember, HandedRoom};
use crate::limits::Block;
use crate::race_run::{Entry, RaceRecord, RaceRun, ResultLine, step_all};

/// Seconds a finished race stays to be looked at by those who haven't gone
/// back to the room.
const LINGER: f32 = 120.0;

/// Somebody coming in.
pub struct Newcomer {
    /// From an earlier connection, and the one to use if they are new.
    pub token: Option<SessionToken>,
    pub new_token: SessionToken,
    /// Display name, already checked.
    pub name: Option<String>,
    /// Signed in: their account as it is saved.
    pub account: Option<SavedAccount>,
    /// They agreed to be shown on airace.fun: else no name in the featured race.
    pub shown: bool,
    /// Where they connect from; only in memory, never logged.
    pub address: Option<IpAddr>,
    pub conn: u64,
}

struct Member {
    /// Also the id of their rider in a race.
    id: u32,
    token: SessionToken,
    name: Option<String>,
    /// Signed in: their account, with what they rode here.
    account: Option<SavedAccount>,
    address: Option<IpAddr>,
    ready: bool,
    /// They chose to spectate rather than ride.
    sits_out: bool,
    /// Their connection, while there is one.
    conn: Option<u64>,
    /// Tick at which it dropped.
    away_since: u64,
    /// Has this connection been sent the room as it is now?
    told: bool,
    /// Has it been told that the race they are in started?
    told_start: bool,
    /// Handed over by the server before: coming back keeps their Ready.
    handed: bool,
}

impl Member {
    fn is_from(&self, block: Block) -> bool {
        self.address.is_some_and(|a| block.contains(a))
    }
}

struct Room {
    settings: RoomSettings,
    /// Longest here first.
    members: Vec<Member>,
    creator: u32,
    /// Whom the creator removed (account, address): they stay out. Not
    /// those who were away: that may be a friend's old tab.
    removed: Vec<(Option<i64>, Option<IpAddr>)>,
    /// The race on now (or just over).
    run: Option<RaceRun>,
    /// Tick at which somebody last did something here.
    touched: u64,
    /// The server is about to update: no race starts.
    updating: bool,
    /// The featured race this room is for, and whether it has started.
    featured: Option<(FeaturedRace, bool)>,
}

impl Room {
    fn view(&self, code: &str) -> RoomView {
        let members = self.members.iter().map(|m| MemberView {
            id: m.id,
            name: m.name.clone(),
            ready: m.ready,
            sits_out: m.sits_out,
            away: m.conn.is_none(),
            racing: self.run.as_ref().is_some_and(|r| r.has(m.id)),
            spectating: self.run.as_ref().is_some_and(|r| r.spectates(m.id)),
        });
        RoomView {
            code: code.to_string(),
            creator: self.creator,
            settings: self.settings,
            members: members.collect(),
            racing: self.run.as_ref().and_then(RaceRun::racing),
            updating: self.updating,
            featured: self.featured.as_ref().map(|(race, _)| FeaturedView {
                race_id: race.id as u64,
                starts_at_ms: race.starts_at_ms.max(0) as u64,
            }),
        }
    }

    /// Has `account` a seat in this featured race?
    fn seated(&self, account: Option<SavedAccount>) -> bool {
        let seats = self.featured.as_ref().map(|(race, _)| &race.seats);
        account.is_some_and(|a| seats.is_some_and(|s| s.iter().any(|seat| seat.account == a.id)))
    }

    /// The featured race starts: those with a seat who are here and riding, and
    /// the stable's horses in all the other places (a seat nobody came for
    /// goes back to the horse that made way). Everyone else watches.
    fn start_featured(&mut self, tick_rate: u32, saves: &mut Vec<Save>) {
        let Some((race, started)) = &mut self.featured else {
            return;
        };
        *started = true;
        let race = race.clone();
        self.save(None, saves);
        let seated = |m: &Member| {
            m.account
                .is_some_and(|a| race.seats.iter().any(|s| s.account == a.id))
        };
        let riding = |m: &Member| !m.sits_out && m.conn.is_some() && seated(m);
        let rode: Vec<i64> = (self.members.iter())
            .filter(|m| riding(m))
            .filter_map(|m| m.account.map(|a| a.id))
            .collect();
        let mut entries: Vec<Entry> = Vec::new();
        for m in self.members.iter_mut() {
            let account = m.account.map_or(-1, |a| a.id);
            let first = !entries
                .iter()
                .any(|e| e.account.is_some_and(|a| a.id == account));
            // The place they ride from: they may have the room open twice.
            if riding(m) && first {
                entries.push(Entry {
                    id: m.id,
                    name: m.name.clone(),
                    account: m.account,
                    address: m.address,
                });
            } else {
                m.sits_out = true;
            }
        }
        let mut horses = race.horses.clone();
        horses.extend(
            race.seats
                .iter()
                .filter(|s| !rode.contains(&s.account))
                .map(|s| s.horse),
        );
        horses.sort_unstable();
        horses.dedup();
        horses.truncate(FEATURED_HORSES.saturating_sub(entries.len()));
        let horses = horses.into_iter().map(|h| race.stable[h].clone());
        let mut run = RaceRun::featured(
            race.rules(),
            race.seed,
            tick_rate,
            entries,
            horses.collect(),
            gallop_horse_code::code_of,
        );
        for m in &mut self.members {
            m.told_start = false;
            if m.sits_out {
                run.spectate(m.id);
            }
        }
        self.run = Some(run);
    }

    /// Did the creator remove `who`? Known by their account; a guest by their
    /// address, so a signed-in friend next to them still gets in.
    fn keeps_out(&self, who: &Newcomer) -> bool {
        let account = who.account.map(|a| a.id);
        self.removed.iter().any(|&(id, address)| match account {
            Some(_) => id == account,
            None => address.is_some() && address == who.address,
        })
    }

    /// A private race is on: nobody new comes in until it is over.
    fn closed(&self) -> bool {
        self.settings.private && self.run.as_ref().is_some_and(|r| r.racing().is_some())
    }

    /// Something changed: everyone is sent the room again.
    fn changed(&mut self) {
        for m in &mut self.members {
            m.told = false;
        }
    }

    fn all_wait(&mut self) {
        for m in &mut self.members {
            m.ready = false;
        }
    }

    /// Everyone here onto the grid of a new race, on a track of its own;
    /// those who sit out spectate it.
    fn start(&mut self, tick_rate: u32, saves: &mut Vec<Save>) {
        self.save(None, saves);
        let bots = self.view("").bots_riding();
        let riders = self.members.iter().filter(|m| !m.sits_out);
        let entries = riders.map(|m| Entry {
            id: m.id,
            name: m.name.clone(),
            account: m.account,
            address: m.address,
        });
        let seed = getrandom::u32().expect("no OS randomness");
        let rules = self.settings.rules();
        let mut run = RaceRun::new(
            rules,
            seed,
            tick_rate,
            entries.collect(),
            bots,
            self.settings.bot_level,
        );
        for m in &mut self.members {
            m.told_start = false;
            if m.sits_out {
                run.spectate(m.id);
            }
        }
        self.run = Some(run);
        self.all_wait();
    }

    /// Saves what signed-in racers rode (only `id`'s, if given), also for
    /// the next race here.
    fn save(&mut self, id: Option<u32>, saves: &mut Vec<Save>) {
        let Some(run) = &self.run else { return };
        for m in &mut self.members {
            if id.is_none_or(|id| id == m.id)
                && let Some(now) = m.account.and_then(|a| run.account(m.id, a))
            {
                m.account = Some(now);
                saves.push(Save {
                    account: now.id,
                    progress_m: now.progress_m,
                    tally: now.tally,
                    place: None,
                });
            }
        }
    }

    /// Member `at` spectates the race on now, unless they are in it.
    fn spectate(&mut self, at: usize) {
        let m = &mut self.members[at];
        if let Some(run) = &mut self.run
            && run.racing().is_some()
            && !run.has(m.id)
        {
            run.spectate(m.id);
            m.told_start = false;
        }
    }

    /// A member is out of the race, if they are in it.
    fn quit_race(&mut self, id: u32, saves: &mut Vec<Save>) {
        self.save(Some(id), saves);
        if let Some(run) = &mut self.run {
            run.retire(id);
            if run.is_empty() && !run.is_featured() {
                self.run = None;
            }
        }
    }

    /// One tick of the race, once it has stepped (`before`: how far it was
    /// before that). A featured race's results go into `over` when it ends;
    /// its room closes once they have been up for a while (`true`).
    fn ride(
        &mut self,
        before: Option<Racing>,
        log: &mut UnseatLog,
        saves: &mut Vec<Save>,
        over: &mut Vec<FeaturedOver>,
    ) -> bool {
        let Some(run) = &mut self.run else {
            return false;
        };
        run.count(log);
        let (now, over_for) = (run.racing(), run.over_for());
        let ended = before.is_some() && now.is_none();
        if ended && let Some((race, _)) = &self.featured {
            over.push(FeaturedOver {
                race: race.id,
                results: run.results(),
                record: run.record(),
            });
        }
        if now != before {
            self.changed(); // the leader's lap, or the race is over
        }
        if ended {
            self.save(None, saves);
        }
        if over_for >= LINGER {
            self.run = None;
            self.changed();
            return self.featured.is_some();
        }
        false
    }

    /// Takes a member out; if it was the creator, the one who has been here
    /// longest takes over (connected ones first).
    fn remove(&mut self, id: u32, saves: &mut Vec<Save>) {
        self.quit_race(id, saves);
        self.members.retain(|m| m.id != id);
        if self.creator == id && self.featured.is_none() {
            let here = self.members.iter().find(|m| m.conn.is_some());
            if let Some(next) = here.or(self.members.first()) {
                self.creator = next.id;
            }
        }
        self.changed();
    }
}

/// A member let in by [`Rooms::enter`].
#[derive(Debug)]
pub struct Entered {
    pub welcome: RoomWelcome,
    /// The connection this one took over from (the same tab, duplicated).
    pub replaced: Option<u64>,
}

/// A featured race that is over, for the schedule.
pub(crate) struct FeaturedOver {
    pub(crate) race: i64,
    pub(crate) results: Vec<ResultLine>,
    /// What is kept of it beside the results.
    pub(crate) record: Option<RaceRecord>,
}

pub struct Rooms {
    /// By code.
    rooms: BTreeMap<String, Room>,
    next_member: u32,
    tick: u64,
    max_races: usize,
    grace_ticks: u64,
    idle_ticks: u64,
    tick_rate: u32,
    /// Ticks between saves of every racer's progress.
    save_every: u64,
    /// Progress still to be saved.
    saves: Vec<Save>,
    /// Connections whose member is out, and why, still to be told.
    out: Vec<(u64, NoRoom)>,
    /// The server is about to update: no race starts.
    updating: bool,
    /// Threads the races step on side by side: as many as there are cores.
    threads: usize,
    /// Now, ms since 1970 (the featured race starts on the clock).
    now_ms: i64,
    /// Members a featured race's room takes: its riders and spectators.
    featured_places: usize,
    /// Featured races that started, and those over with their results, still
    /// to be written down.
    featured_started: Vec<i64>,
    featured_over: Vec<FeaturedOver>,
}

impl Rooms {
    pub fn new(config: &Config) -> Self {
        Self {
            rooms: BTreeMap::new(),
            next_member: 1,
            tick: 0,
            max_races: config.max_races as usize,
            grace_ticks: config.grace_ticks(),
            idle_ticks: config.room_idle_s as u64 * config.tick_rate as u64,
            tick_rate: config.tick_rate,
            save_every: (config.save_progress_s.max(1) * config.tick_rate.max(1)) as u64,
            saves: Vec::new(),
            out: Vec::new(),
            updating: false,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
            now_ms: 0,
            featured_places: RACE_RIDERS_MAX + config.max_spectators as usize,
            featured_started: Vec::new(),
            featured_over: Vec::new(),
        }
    }

    /// The featured race whose field is fixed gets its room, unless it has
    /// one (the schedule hands it over every few seconds).
    pub fn feature(&mut self, race: FeaturedRace) {
        let known = |r: &Room| r.featured.as_ref().is_some_and(|(f, _)| f.id == race.id);
        if self.rooms.values().any(known) {
            return;
        }
        let code = self.open_room(Some(featured_code(race.id)));
        let room = self.rooms.get_mut(&code).expect("room just opened");
        room.settings = RoomSettings {
            laps: race.laps,
            lap_km: race.lap_km,
            bots: race.horses.len() as u32,
            bot_level: BotLevel::Medium,
            private: false,
        }
        .cleaned();
        room.featured = Some((race, false));
    }

    /// `account` goes by `name` in the featured race from now on (none: they
    /// took back being shown on airace.fun), if they are in it.
    pub fn show(&mut self, account: i64, name: Option<String>) {
        for room in self.rooms.values_mut().filter(|r| r.featured.is_some()) {
            for m in &mut room.members {
                if m.account.is_some_and(|a| a.id == account) {
                    m.name = name.clone();
                }
            }
            if let Some(run) = &mut room.run {
                run.rename(account, name.clone());
            }
            room.changed();
        }
    }

    /// Featured races started since the last call.
    pub fn featured_started(&mut self) -> Vec<i64> {
        std::mem::take(&mut self.featured_started)
    }

    /// Featured races over since the last call, with their results.
    pub(crate) fn featured_over(&mut self) -> Vec<FeaturedOver> {
        std::mem::take(&mut self.featured_over)
    }

    /// The featured race's room, for the pages (`/featured`): its code, the
    /// race and whether it runs; `null` when there is none.
    pub fn featured_json(&self) -> String {
        let room = self.rooms.iter().find(|(_, r)| r.featured.is_some());
        let Some((code, room)) = room else {
            return "null".into();
        };
        let (race, started) = room.featured.as_ref().expect("found above");
        json!({
            "code": code,
            "race": race.id,
            "started": started,
            "racing": room.run.as_ref().is_some_and(|run| run.racing().is_some()),
            "watching": room.members.len(),
        })
        .to_string()
    }

    /// The server is about to update: no race starts from now on, and
    /// everyone in a room is told so.
    pub fn set_updating(&mut self) {
        self.updating = true;
        for room in self.rooms.values_mut() {
            room.updating = true;
            room.changed();
        }
    }

    /// Is a race on in any room (its countdown too)?
    pub fn racing(&self) -> bool {
        let runs = self.rooms.values().filter_map(|r| r.run.as_ref());
        runs.into_iter().any(|run| run.racing().is_some())
    }

    /// The rooms for the next server: their members, settings and creator,
    /// without the race (none should be on).
    pub fn hand_over(&self) -> Vec<HandedRoom> {
        // The featured race's room is opened again from the schedule.
        let rooms = self.rooms.iter().filter(|(_, r)| r.featured.is_none());
        let rooms = rooms.map(|(code, room)| HandedRoom {
            code: code.clone(),
            settings: room.settings,
            creator: room.creator,
            members: (room.members.iter())
                .map(|m| HandedMember {
                    id: m.id,
                    token: m.token,
                    name: m.name.clone(),
                    account: m.account,
                    ready: m.ready,
                    sits_out: m.sits_out,
                })
                .collect(),
            removed: room
                .removed
                .iter()
                .filter_map(|&(account, _)| account)
                .collect(),
        });
        rooms.collect()
    }

    /// Carries on with the rooms the server before handed over: their
    /// members wait for their connection as after a drop.
    pub fn take_over(&mut self, rooms: &[HandedRoom]) {
        for h in rooms {
            if h.members.is_empty() || self.rooms.contains_key(&h.code) {
                continue;
            }
            let members = h.members.iter().map(|m| Member {
                id: m.id,
                token: m.token,
                name: m.name.clone(),
                account: m.account,
                address: None,
                ready: m.ready,
                sits_out: m.sits_out,
                conn: None,
                away_since: self.tick,
                told: false,
                told_start: false,
                handed: true,
            });
            let room = Room {
                settings: h.settings.cleaned(),
                members: members.collect(),
                creator: h.creator,
                removed: h.removed.iter().map(|&a| (Some(a), None)).collect(),
                run: None,
                touched: self.tick,
                updating: self.updating,
                featured: None,
            };
            self.next_member =
                (room.members.iter().map(|m| m.id + 1)).fold(self.next_member, u32::max);
            self.rooms.insert(h.code.clone(), room);
        }
    }

    /// Players in rooms, those waiting to reconnect too.
    pub fn member_count(&self) -> usize {
        self.rooms.values().map(|r| r.members.len()).sum()
    }

    /// Places held by members from `block`, waiting ones too.
    pub fn places_from(&self, block: Block) -> usize {
        let members = self.rooms.values().flat_map(|r| &r.members);
        members.filter(|m| m.is_from(block)).count()
    }

    /// Of the members from `block` whose connection dropped, the one
    /// waiting longest: for how many ticks, and their id.
    pub fn longest_away(&self, block: Block) -> Option<(u64, u32)> {
        let members = self.rooms.values().flat_map(|r| &r.members);
        members
            .filter(|m| m.is_from(block) && m.conn.is_none())
            .map(|m| (self.tick - m.away_since, m.id))
            .max()
    }

    /// Takes a member out of their room (and its race) right away.
    pub fn remove(&mut self, id: u32) {
        for room in self.rooms.values_mut() {
            if room.members.iter().any(|m| m.id == id) {
                room.remove(id, &mut self.saves);
            }
        }
        self.close_empty();
    }

    pub fn room_count(&self) -> usize {
        self.rooms.len()
    }

    /// Lets a player into a room (`mode`: [`Mode::CreateRace`] or
    /// [`Mode::JoinRace`]). With the token of a member of that room they get
    /// their place back; otherwise they are new, if the server has `space`
    /// for another player. `Err`: what to answer instead.
    pub fn enter(
        &mut self,
        mode: &Mode,
        mut who: Newcomer,
        space: bool,
    ) -> Result<Entered, ServerMsg> {
        let code = match mode {
            Mode::JoinRace(typed) => {
                let code = clean_code(typed).filter(|c| self.rooms.contains_key(c));
                Some(code.ok_or(ServerMsg::NoRoom(NoRoom::NoSuchRace))?)
            }
            _ => None,
        };
        let featured = code
            .as_ref()
            .is_some_and(|c| self.rooms[c].featured.is_some());
        if featured && who.account.is_some() && !who.shown {
            who.name = None;
        }
        if let Some(code) = &code
            && let Some(back) = self.come_back(code, &who)
        {
            return Ok(back);
        }
        if code.as_ref().is_some_and(|c| self.rooms[c].keeps_out(&who)) {
            return Err(ServerMsg::NoRoom(NoRoom::Removed));
        }
        if code.as_ref().is_some_and(|c| self.rooms[c].closed()) {
            return Err(ServerMsg::NoRoom(NoRoom::Started));
        }
        if !space {
            return Err(ServerMsg::ServerFull);
        }
        let code = match code {
            Some(code) => {
                let room = &self.rooms[&code];
                let places = match room.featured {
                    Some(_) => self.featured_places,
                    None => RACE_RIDERS_MAX,
                };
                if room.members.len() >= places {
                    return Err(ServerMsg::NoRoom(NoRoom::RaceFull));
                }
                code
            }
            None => {
                if self.rooms.len() >= self.max_races {
                    return Err(ServerMsg::NoRoom(NoRoom::TooManyRaces));
                }
                self.open_room(None)
            }
        };
        let id = self.next_member;
        self.next_member += 1;
        let room = self.rooms.get_mut(&code).expect("room just found");
        // In the featured race only those with a seat ride.
        let sits_out = room.featured.is_some() && !room.seated(who.account);
        room.members.push(Member {
            id,
            token: who.new_token,
            name: who.name,
            account: who.account,
            address: who.address,
            ready: false,
            sits_out,
            conn: Some(who.conn),
            away_since: 0,
            told: false,
            told_start: false,
            handed: false,
        });
        if room.members.len() == 1 && room.featured.is_none() {
            room.creator = id;
        }
        room.spectate(room.members.len() - 1);
        room.touched = self.tick;
        room.changed();
        Ok(Entered {
            welcome: RoomWelcome {
                session_token: who.new_token,
                member_id: id,
            },
            replaced: None,
        })
    }

    /// The member with that token gets their place back, on "Wait for me",
    /// and in the race if they are in it. (Signed in as somebody else
    /// since, they are somebody else.)
    fn come_back(&mut self, code: &str, who: &Newcomer) -> Option<Entered> {
        let token = who.token?;
        let room = self.rooms.get_mut(code)?;
        let account = who.account.map(|a| a.id);
        let m = (room.members.iter_mut())
            .find(|m| m.token == token && m.account.map(|a| a.id) == account)?;
        let replaced = m.conn.replace(who.conn);
        m.name = who.name.clone();
        m.address = who.address;
        // Back after a drop: "Wait for me", unless an update moved them.
        m.ready &= std::mem::take(&mut m.handed);
        m.told_start = false;
        let member_id = m.id;
        if let Some(run) = &mut room.run {
            run.reconnect(member_id);
        }
        room.touched = self.tick;
        room.changed();
        Some(Entered {
            welcome: RoomWelcome {
                session_token: token,
                member_id,
            },
            replaced,
        })
    }

    /// A new room under `wanted` if that code is free, else a random one.
    fn open_room(&mut self, wanted: Option<String>) -> String {
        let code = match wanted.filter(|c| !self.rooms.contains_key(c)) {
            Some(code) => code,
            None => loop {
                let code = random_code();
                if !self.rooms.contains_key(&code) {
                    break code;
                }
            },
        };
        let room = Room {
            settings: RoomSettings::default(),
            members: Vec::new(),
            creator: 0,
            removed: Vec::new(),
            run: None,
            touched: self.tick,
            updating: self.updating,
            featured: None,
        };
        self.rooms.insert(code.clone(), room);
        code
    }

    /// The race `conn` is in, and their rider in it.
    fn race_of(&mut self, conn: u64) -> Option<(&mut RaceRun, u32)> {
        let (_, room, at) = find(&mut self.rooms, conn)?;
        Some((room.run.as_mut()?, room.members[at].id))
    }

    /// A racer's input (see [`crate::game::GameServer::queue_input`]).
    pub fn queue_input(&mut self, conn: u64, seq: u32, input: Input, target: u32) {
        if let Some((run, id)) = self.race_of(conn) {
            run.queue_input(id, seq, input, target);
        }
    }

    /// Somebody who finished picks whom to watch.
    pub fn watch_pick(&mut self, conn: u64, pick: WatchPick) {
        if let Some((run, id)) = self.race_of(conn) {
            run.pick(id, pick);
        }
    }

    /// Racers' progress to save now: what is due, with `all` also of
    /// everyone still racing (on shutdown).
    pub fn progress_to_save(&mut self, all: bool) -> Vec<Save> {
        if all {
            for room in self.rooms.values_mut() {
                room.save(None, &mut self.saves);
            }
        }
        std::mem::take(&mut self.saves)
    }

    /// What somebody in a room does; what they may not do is ignored.
    pub fn act(&mut self, conn: u64, action: RoomAction) {
        let tick = self.tick;
        let Some((code, room, at)) = find(&mut self.rooms, conn) else {
            return;
        };
        let me = room.members[at].id;
        let creator = room.creator == me && room.featured.is_none();
        let mut removed = None;
        if room.featured.is_some() {
            // Ride (those with a seat) or watch; go back to the room; leave.
            let may = match action {
                RoomAction::SitOut(false) => room.seated(room.members[at].account),
                RoomAction::SitOut(true) | RoomAction::QuitRace | RoomAction::Leave => true,
                _ => false,
            };
            if !may {
                return;
            }
        }
        match action {
            RoomAction::Ready(ready) if !creator => {
                let m = &mut room.members[at];
                (m.ready, m.sits_out) = (ready, false);
            }
            RoomAction::SitOut(sit_out) => {
                let m = &mut room.members[at];
                (m.ready, m.sits_out) = (false, sit_out);
                if sit_out {
                    room.spectate(at);
                }
            }
            RoomAction::Settings(settings) if creator => {
                let settings = settings.cleaned();
                if !settings.same_race(&room.settings) {
                    room.all_wait();
                }
                room.settings = settings;
            }
            RoomAction::Remove(id) if creator && id != me => {
                let Some(gone) = room.members.iter().find(|m| m.id == id) else {
                    return;
                };
                removed = gone.conn;
                if removed.is_some() {
                    let who = (gone.account.map(|a| a.id), gone.address);
                    room.removed.push(who);
                }
                room.remove(id, &mut self.saves);
            }
            RoomAction::Start if creator && room.view(code).can_start() => {
                room.start(self.tick_rate, &mut self.saves);
            }
            RoomAction::QuitRace => room.quit_race(me, &mut self.saves),
            RoomAction::Leave => room.remove(me, &mut self.saves),
            _ => return,
        }
        room.touched = tick;
        room.changed();
        self.out.extend(removed.map(|c| (c, NoRoom::Removed)));
        self.close_empty();
    }

    /// A connection dropped: its member is away and not ready.
    pub fn disconnect(&mut self, conn: u64) {
        let tick = self.tick;
        if let Some((_, room, at)) = find(&mut self.rooms, conn) {
            let m = &mut room.members[at];
            m.conn = None;
            m.away_since = tick;
            m.ready = false;
            let id = m.id;
            room.save(Some(id), &mut self.saves);
            if let Some(run) = &mut room.run {
                run.disconnect(id);
            }
            room.changed();
        }
    }

    /// Once a tick: featured races due start (`now_ms`: the time, ms since
    /// 1970), the races move on (`log`: which knock-offs counted lately, on
    /// every road), members who stayed away too long go, and rooms nobody
    /// touched for a long time close, as does a featured race's once its
    /// results have been up for a while.
    pub fn tick(&mut self, log: &mut UnseatLog, now_ms: i64) {
        self.tick += 1;
        self.now_ms = now_ms;
        let (tick, grace) = (self.tick, self.grace_ticks);
        let save = tick.is_multiple_of(self.save_every);
        for room in self.rooms.values_mut() {
            let due = room.featured.as_ref().is_some_and(|(race, started)| {
                !started && !room.updating && now_ms >= race.starts_at_ms
            });
            if due {
                room.start_featured(self.tick_rate, &mut self.saves);
                room.changed();
                let (race, _) = room.featured.as_ref().expect("due above");
                self.featured_started.push(race.id);
            }
        }
        // The races step, side by side if there are several (M27 E); then,
        // room after room, what they change beyond themselves.
        let mut runs: Vec<&mut RaceRun> = (self.rooms.values_mut())
            .filter_map(|r| r.run.as_mut())
            .collect();
        let mut before: Vec<Option<Racing>> = runs.iter().map(|r| r.racing()).collect();
        step_all(&mut runs, self.threads);
        before.reverse();
        for room in self.rooms.values_mut() {
            if room.run.is_some() {
                room.touched = tick;
                let before = before.pop().expect("every race stepped above");
                let over = &mut self.featured_over;
                if room.ride(before, log, &mut self.saves, over) {
                    let conns = room.members.drain(..).filter_map(|m| m.conn);
                    self.out.extend(conns.map(|c| (c, NoRoom::Over)));
                }
                if save {
                    room.save(None, &mut self.saves);
                }
            }
            let late = |m: &Member| m.conn.is_none() && tick - m.away_since >= grace;
            while let Some(id) = room.members.iter().find(|m| late(m)).map(|m| m.id) {
                room.remove(id, &mut self.saves);
            }
            if room.featured.is_none() && tick - room.touched >= self.idle_ticks {
                let conns = room.members.drain(..).filter_map(|m| m.conn);
                self.out.extend(conns.map(|c| (c, NoRoom::Idle)));
            }
        }
        self.close_empty();
    }

    /// Closes the rooms nobody is in, but a featured race's until it has run.
    fn close_empty(&mut self) {
        let wanted = |r: &Room| {
            let featured = r.featured.as_ref();
            featured.is_some_and(|(_, started)| !started || r.run.is_some())
        };
        self.rooms.retain(|_, r| !r.members.is_empty() || wanted(r));
    }

    /// Sends what is due with `send(conn, message)`, which says whether it
    /// went out: a slow connection gets the room as it is then next time.
    pub fn deliver(&mut self, mut send: impl FnMut(u64, ServerMsg) -> bool) {
        for (conn, why) in self.out.drain(..) {
            send(conn, ServerMsg::NoRoom(why));
        }
        for (code, room) in &mut self.rooms {
            if room.members.iter().any(|m| !m.told) {
                let view = room.view(code);
                for m in &mut room.members {
                    if let (false, Some(conn)) = (m.told, m.conn) {
                        m.told = send(conn, ServerMsg::Room(view.clone()));
                    }
                }
            }
            let Some(run) = &mut room.run else { continue };
            // First that it started, then what happens in it.
            let mut conns = BTreeMap::new();
            for m in room.members.iter_mut().filter(|m| run.has(m.id)) {
                let Some(conn) = m.conn else { continue };
                if !m.told_start {
                    m.told_start = send(conn, ServerMsg::RaceStart(Box::new(run.start(m.id))));
                }
                if m.told_start {
                    conns.insert(m.id, conn);
                }
            }
            run.snapshots(|id, snap| {
                let conn = conns.get(&id);
                conn.is_some_and(|&c| send(c, ServerMsg::Snapshot(Box::new(snap))))
            });
        }
    }

    /// The open races, for the Race page (`GET /races`): not the private
    /// ones, nor those everyone has dropped out of.
    pub fn list_json(&self) -> String {
        let open = self
            .rooms
            .iter()
            .filter(|(_, r)| r.featured.is_none() && !r.settings.private)
            .filter(|(_, r)| r.members.iter().any(|m| m.conn.is_some()));
        let list: Vec<_> = open
            .map(|(code, r)| {
                let creator = r.members.iter().find(|m| m.id == r.creator);
                json!({
                    "code": code,
                    "creator": { "id": r.creator, "name": creator.and_then(|m| m.name.as_ref()) },
                    "players": r.members.len(),
                    "max_players": RACE_RIDERS_MAX,
                    "laps": r.settings.laps,
                    "lap_km": r.settings.lap_km,
                    "racing": r.run.as_ref().is_some_and(|run| run.racing().is_some()),
                })
            })
            .collect();
        json!(list).to_string()
    }
}

/// The room `conn` is in, and which member it is.
fn find(rooms: &mut BTreeMap<String, Room>, conn: u64) -> Option<(&String, &mut Room, usize)> {
    rooms.iter_mut().find_map(|(code, room)| {
        let at = room.members.iter().position(|m| m.conn == Some(conn))?;
        Some((code, room, at))
    })
}

/// The featured race's room code, the same for a race whichever server opens
/// it (an update in the last 10 minutes keeps everybody's link; the featured
/// race is public, so a code anybody can work out is no harm).
pub fn featured_code(race: i64) -> String {
    let n = CODE_CHARS.len() as u64;
    let mut k = (race as u64).wrapping_mul(0x9E37_79B9) % n.pow(CODE_LEN as u32);
    (0..CODE_LEN)
        .map(|_| {
            let c = CODE_CHARS[(k % n) as usize] as char;
            k /= n;
            c
        })
        .collect()
}

/// Four random letters and digits. From the OS, so a private race's code
/// can't be worked out from another's.
fn random_code() -> String {
    (0..CODE_LEN)
        .map(|_| getrandom::u32().expect("no OS randomness") as usize)
        .map(|n| CODE_CHARS[n % CODE_CHARS.len()] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rooms where a tick is a second, with a 3 s grace.
    fn rooms() -> Rooms {
        Rooms::new(&Config {
            tick_rate: 1,
            reconnect_grace_s: 3.0,
            max_races: 3,
            room_idle_s: 60,
            ..Config::default()
        })
    }

    /// Somebody new on connection `conn`, with that number as their token.
    fn newcomer(conn: u64) -> Newcomer {
        Newcomer {
            token: None,
            new_token: [conn as u8; 16],
            name: None,
            account: None,
            shown: true,
            address: None,
            conn,
        }
    }

    /// The one who came on connection `before` again, now on `conn`.
    fn again(before: u64, conn: u64) -> Newcomer {
        Newcomer {
            token: Some([before as u8; 16]),
            ..newcomer(conn)
        }
    }

    fn enter(r: &mut Rooms, mode: Mode, conn: u64) -> Result<Entered, ServerMsg> {
        r.enter(&mode, newcomer(conn), true)
    }

    fn tick(r: &mut Rooms) {
        r.tick(&mut UnseatLog::new(1), 0);
    }

    /// A room made on connection 1; its code.
    fn create(r: &mut Rooms) -> String {
        enter(r, Mode::CreateRace, 1).unwrap();
        find(&mut r.rooms, 1).unwrap().0.clone()
    }

    fn join(r: &mut Rooms, code: &str, conn: u64) -> u32 {
        let entered = enter(r, Mode::JoinRace(code.into()), conn).unwrap();
        entered.welcome.member_id
    }

    fn view(r: &Rooms, code: &str) -> RoomView {
        r.rooms[code].view(code)
    }

    #[test]
    fn an_update_lets_no_race_start_and_hands_the_room_over() {
        let mut r = rooms();
        let code = create(&mut r);
        let b = join(&mut r, &code, 2);
        r.act(2, RoomAction::Ready(true));
        assert!(view(&r, &code).can_start());
        r.set_updating();
        assert!(view(&r, &code).updating);
        assert!(!view(&r, &code).can_start());
        r.act(1, RoomAction::Start);
        assert!(!r.racing(), "no race starts while updating");

        let mut next = rooms();
        next.take_over(&r.hand_over());
        let room = view(&next, &code);
        assert!(!room.updating, "the next server isn't updating");
        assert_eq!(room.creator, view(&r, &code).creator);
        assert_eq!(room.members.len(), 2);
        assert!(room.members.iter().all(|m| m.away), "waiting for everyone");
        // Back with their token: the same member, still ready.
        let back = next.enter(&Mode::JoinRace(code.clone()), again(2, 7), true);
        assert_eq!(back.unwrap().welcome.member_id, b);
        let room = view(&next, &code);
        assert!(room.members.iter().find(|m| m.id == b).unwrap().ready);
        // A newcomer gets a new member id.
        assert!(join(&mut next, &code, 8) > b);
        // A drop after that is "Wait for me" again.
        next.disconnect(7);
        next.enter(&Mode::JoinRace(code.clone()), again(2, 9), true)
            .unwrap();
        assert!(
            !view(&next, &code)
                .members
                .iter()
                .find(|m| m.id == b)
                .unwrap()
                .ready
        );
    }

    #[test]
    fn a_race_on_holds_the_update() {
        let mut r = rooms();
        let code = create(&mut r);
        r.act(1, RoomAction::Start);
        assert!(r.racing(), "the countdown counts");
        r.set_updating();
        assert!(r.racing(), "it goes on");
        assert!(view(&r, &code).racing.is_some());
    }

    #[test]
    fn the_one_waiting_longest_from_an_address_can_be_removed() {
        let mut r = rooms();
        let home: IpAddr = "203.0.113.5".parse().unwrap();
        let other: IpAddr = "203.0.113.6".parse().unwrap();
        let from = |conn, address| Newcomer {
            address: Some(address),
            ..newcomer(conn)
        };
        r.enter(&Mode::CreateRace, from(1, home), true).unwrap();
        let code = find(&mut r.rooms, 1).unwrap().0.clone();
        let join = Mode::JoinRace(code.clone());
        let b = r.enter(&join, from(2, home), true).unwrap();
        r.enter(&join, from(3, other), true).unwrap();
        let [home, other] = [home, other].map(|ip| crate::limits::blocks(ip)[0].0);
        assert_eq!((r.places_from(home), r.places_from(other)), (2, 1));
        assert_eq!(r.longest_away(home), None);
        r.disconnect(2);
        tick(&mut r);
        r.disconnect(1);
        r.disconnect(3);
        let b = b.welcome.member_id;
        assert_eq!(r.longest_away(home), Some((1, b)));
        r.remove(b);
        assert_eq!((r.places_from(home), r.places_from(other)), (1, 1));
        assert_eq!(view(&r, &code).members.len(), 2);
    }

    /// Everything sent now, by connection.
    fn sent(r: &mut Rooms) -> Vec<(u64, ServerMsg)> {
        let mut all = Vec::new();
        r.deliver(|conn, msg| {
            all.push((conn, msg));
            true
        });
        all
    }

    #[test]
    fn only_the_creator_starts_and_only_when_all_are_ready() {
        let mut r = rooms();
        let code = create(&mut r);
        join(&mut r, &code, 2);
        join(&mut r, &code.to_lowercase(), 3);
        r.act(2, RoomAction::Ready(true));
        r.act(1, RoomAction::Start);
        assert!(view(&r, &code).racing.is_none(), "3 still waits");
        r.act(3, RoomAction::Ready(true));
        r.act(2, RoomAction::Start);
        assert!(view(&r, &code).racing.is_none(), "2 isn't the creator");
        r.act(3, RoomAction::Ready(false));
        r.act(1, RoomAction::Start);
        assert!(view(&r, &code).racing.is_none(), "3 changed their mind");
        r.act(3, RoomAction::Ready(true));
        r.act(1, RoomAction::Start);
        let v = view(&r, &code);
        assert!(v.racing.is_some());
        assert!(v.members.iter().all(|m| !m.ready), "ready again each race");
    }

    #[test]
    fn another_race_sets_everyone_back_to_waiting() {
        let mut r = rooms();
        let code = create(&mut r);
        join(&mut r, &code, 2);
        r.act(2, RoomAction::Ready(true));
        let private = RoomSettings {
            private: true,
            ..RoomSettings::default()
        };
        r.act(1, RoomAction::Settings(private));
        assert!(view(&r, &code).can_start(), "the same race, only unlisted");
        let longer = RoomSettings {
            laps: 99,
            ..private
        };
        r.act(2, RoomAction::Settings(longer));
        assert_eq!(view(&r, &code).settings, private, "2 isn't the creator");
        r.act(1, RoomAction::Settings(longer));
        let v = view(&r, &code);
        assert_eq!(v.settings.laps, 10);
        assert!(!v.can_start());
    }

    #[test]
    fn the_longest_there_takes_over_and_an_empty_room_closes() {
        let mut r = rooms();
        let code = create(&mut r);
        let second = join(&mut r, &code, 2);
        let third = join(&mut r, &code, 3);
        r.act(1, RoomAction::Leave);
        assert_eq!(view(&r, &code).creator, second);
        // Away, but still back in time: they stay the creator.
        r.disconnect(2);
        tick(&mut r);
        assert_eq!(view(&r, &code).creator, second);
        for _ in 0..3 {
            tick(&mut r);
        }
        assert_eq!(view(&r, &code).creator, third);
        assert_eq!(r.member_count(), 1);
        r.act(3, RoomAction::Leave);
        assert_eq!(r.room_count(), 0);
    }

    #[test]
    fn a_dropped_member_comes_back_with_their_token() {
        let mut r = rooms();
        let code = create(&mut r);
        let id = join(&mut r, &code, 2);
        r.act(2, RoomAction::Ready(true));
        r.disconnect(2);
        let v = view(&r, &code);
        assert!(v.members[1].away && !v.members[1].ready);
        let join_again = Mode::JoinRace(code.clone());
        // Even with no space left for new players.
        let back = r.enter(&join_again, again(2, 5), false);
        let back = back.unwrap();
        assert_eq!((back.welcome.member_id, back.replaced), (id, None));
        assert!(!view(&r, &code).members[1].away);
        // A duplicated tab takes the place over.
        let dup = r.enter(&join_again, again(2, 6), true);
        assert_eq!(dup.unwrap().replaced, Some(5));
        assert_eq!(r.member_count(), 2);
        // The old connection's end changes nothing any more.
        r.disconnect(5);
        assert!(!view(&r, &code).members[1].away);
    }

    #[test]
    fn rooms_refuse_wrong_codes_and_fill_up() {
        let mut r = rooms();
        let code = create(&mut r);
        let refused = |r: &mut Rooms, mode, conn| enter(r, mode, conn).unwrap_err();
        for wrong in ["", "nonsense", "K0QM"] {
            let msg = refused(&mut r, Mode::JoinRace(wrong.into()), 50);
            assert_eq!(msg, ServerMsg::NoRoom(NoRoom::NoSuchRace));
        }
        for conn in 2..=RACE_RIDERS_MAX as u64 {
            join(&mut r, &code, conn);
        }
        let msg = refused(&mut r, Mode::JoinRace(code.clone()), 50);
        assert_eq!(msg, ServerMsg::NoRoom(NoRoom::RaceFull));
        enter(&mut r, Mode::CreateRace, 51).unwrap();
        enter(&mut r, Mode::CreateRace, 52).unwrap();
        let msg = refused(&mut r, Mode::CreateRace, 53);
        assert_eq!(msg, ServerMsg::NoRoom(NoRoom::TooManyRaces));
        let full = r.enter(&Mode::CreateRace, newcomer(54), false);
        assert_eq!(full.unwrap_err(), ServerMsg::ServerFull);
    }

    #[test]
    fn the_creator_can_remove_somebody() {
        let mut r = rooms();
        let code = create(&mut r);
        let second = join(&mut r, &code, 2);
        let creator = view(&r, &code).creator;
        sent(&mut r);
        r.act(2, RoomAction::Remove(creator));
        r.act(1, RoomAction::Remove(creator));
        assert_eq!(r.member_count(), 2, "nobody removes the creator");
        r.act(1, RoomAction::Remove(second));
        let sent = sent(&mut r);
        assert_eq!(sent[0], (2, ServerMsg::NoRoom(NoRoom::Removed)));
        assert_eq!(sent[1], (1, ServerMsg::Room(view(&r, &code))));
        assert_eq!(sent.len(), 2);
    }

    #[test]
    fn somebody_removed_stays_out() {
        let mut r = rooms();
        let code = create(&mut r);
        let join = Mode::JoinRace(code.clone());
        let from = |conn, ip: &str, account: Option<i64>| Newcomer {
            address: Some(ip.parse().unwrap()),
            account: account.map(|id| SavedAccount {
                id,
                progress_m: 0.0,
                tally: Default::default(),
                place: None,
            }),
            ..newcomer(conn)
        };
        let out = ServerMsg::NoRoom(NoRoom::Removed);
        // A guest, known by their address.
        let guest = r.enter(&join, from(2, "203.0.113.2", None), true).unwrap();
        r.act(1, RoomAction::Remove(guest.welcome.member_id));
        let again = r.enter(&join, from(3, "203.0.113.2", None), true);
        assert_eq!(again.unwrap_err(), out);
        // Others still get in: from elsewhere, or signed in next to them.
        r.enter(&join, from(4, "203.0.113.4", None), true).unwrap();
        let ada = r
            .enter(&join, from(5, "203.0.113.2", Some(7)), true)
            .unwrap();
        // Signed in, known by their account wherever they are.
        r.act(1, RoomAction::Remove(ada.welcome.member_id));
        let again = r.enter(&join, from(6, "203.0.113.6", Some(7)), true);
        assert_eq!(again.unwrap_err(), out);
        // Another race is open to them.
        r.enter(&Mode::CreateRace, from(7, "203.0.113.2", None), true)
            .unwrap();
        // Somebody who lost the connection may come back, removed or not.
        let friend = r.enter(&join, from(8, "203.0.113.8", None), true).unwrap();
        r.disconnect(8);
        r.act(1, RoomAction::Remove(friend.welcome.member_id));
        r.enter(&join, from(9, "203.0.113.8", None), true).unwrap();
    }

    #[test]
    fn everyone_is_sent_the_room_once_per_change() {
        let mut r = rooms();
        let code = create(&mut r);
        join(&mut r, &code, 2);
        assert_eq!(sent(&mut r).len(), 2);
        assert!(sent(&mut r).is_empty());
        r.act(2, RoomAction::Ready(true));
        // A connection that couldn't take it is sent the latest next time.
        r.deliver(|conn, _| conn == 1);
        let late = sent(&mut r);
        assert_eq!(late, vec![(2, ServerMsg::Room(view(&r, &code)))]);
    }

    #[test]
    fn a_room_nobody_touches_closes() {
        let mut r = rooms();
        let code = create(&mut r);
        join(&mut r, &code, 2);
        for _ in 0..59 {
            tick(&mut r);
        }
        r.act(2, RoomAction::Ready(true));
        for _ in 0..59 {
            tick(&mut r);
        }
        assert_eq!(r.room_count(), 1);
        tick(&mut r);
        assert_eq!(r.room_count(), 0);
        let idle = ServerMsg::NoRoom(NoRoom::Idle);
        assert_eq!(sent(&mut r), vec![(1, idle.clone()), (2, idle)]);
    }

    /// A room on connection 1 (signed in, 2 km so far) and 2 (a guest), in
    /// a race of one lap of 3 km at 20 ticks a second, with a bot.
    fn racing() -> (Rooms, String) {
        let mut r = Rooms::new(&Config {
            reconnect_grace_s: 3.0,
            ..Config::default()
        });
        let ada = Newcomer {
            account: Some(SavedAccount {
                id: 5,
                progress_m: 2_000.0,
                tally: Default::default(),
                place: Some(0.5),
            }),
            ..newcomer(1)
        };
        r.enter(&Mode::CreateRace, ada, true).unwrap();
        let code = find(&mut r.rooms, 1).unwrap().0.clone();
        join(&mut r, &code, 2);
        let short = RoomSettings {
            laps: 1,
            lap_km: 3,
            bots: 1,
            private: false,
            ..RoomSettings::default()
        };
        r.act(1, RoomAction::Settings(short));
        start(&mut r);
        (r, code)
    }

    fn start(r: &mut Rooms) {
        r.act(2, RoomAction::Ready(true));
        r.act(1, RoomAction::Start);
    }

    /// A second goes by; what was sent.
    fn second(r: &mut Rooms, log: &mut UnseatLog) -> Vec<(u64, ServerMsg)> {
        let mut all = Vec::new();
        for _ in 0..20 {
            r.tick(log, 0);
            all.extend(sent(r));
        }
        all
    }

    /// The kinds of message sent to `conn`.
    fn kinds(sent: &[(u64, ServerMsg)], conn: u64) -> Vec<&'static str> {
        let to = sent.iter().filter(|(c, _)| *c == conn);
        to.map(|(_, msg)| match msg {
            ServerMsg::Room(_) => "room",
            ServerMsg::RaceStart(_) => "start",
            ServerMsg::Snapshot(_) => "snapshot",
            _ => "other",
        })
        .collect()
    }

    #[test]
    fn a_whole_race_from_the_room_to_the_results_and_again() {
        use gallop_shared::bot::Bot;
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        let first = second(&mut r, &mut log);
        for conn in [1, 2] {
            let kinds = kinds(&first, conn);
            assert_eq!(kinds[..3], ["room", "start", "snapshot"]);
            assert_eq!(kinds.len(), 22);
        }
        // A third comes late: they spectate, and can go back to the room.
        let third = join(&mut r, &code, 3);
        let late = kinds(&second(&mut r, &mut log), 3);
        assert_eq!(late[..3], ["room", "start", "snapshot"]);
        r.act(3, RoomAction::QuitRace);
        r.act(3, RoomAction::Ready(true));
        assert_eq!(kinds(&second(&mut r, &mut log), 3), vec!["room"]);
        let racing = view(&r, &code).racing.unwrap();
        assert_eq!((racing.laps_done, racing.laps), (0, 1));

        let mut bots = [Bot::new(1), Bot::new(2)];
        let mut seq = 0;
        let mut table = None;
        while view(&r, &code).racing.is_some() {
            seq += 1;
            for (k, conn) in [1, 2].into_iter().enumerate() {
                let (run, id) = r.race_of(conn).unwrap();
                if let Some(input) = run.bot_input(id, &mut bots[k]) {
                    r.queue_input(conn, seq, input, 0);
                }
            }
            r.tick(&mut log, 0);
            for (_, msg) in sent(&mut r) {
                if let ServerMsg::Snapshot(snap) = msg
                    && let Some(race) = snap.race
                {
                    table = Some(race);
                }
            }
            assert!(seq < 20 * 600, "the race never ends");
        }
        let table = table.unwrap();
        assert!(table.over && table.lines.iter().any(|l| !l.bot && l.finish.is_some()));
        // Saved as soon as it is over, the place on the endless road left alone.
        let saves = r.progress_to_save(false);
        let last = saves.last().unwrap();
        assert!(saves.iter().all(|s| s.account == 5 && s.place.is_none()));
        assert!((4_500.0..5_300.0).contains(&last.progress_m), "{last:?}");

        // Back in the room; the next race carries the km on.
        r.act(1, RoomAction::QuitRace);
        r.act(2, RoomAction::QuitRace);
        assert!(r.rooms[&code].run.is_none());
        r.act(3, RoomAction::Ready(true));
        start(&mut r);
        let again = second(&mut r, &mut log);
        assert_eq!(kinds(&again, 3)[..3], ["room", "start", "snapshot"]);
        let mine = again.iter().find_map(|(conn, msg)| match msg {
            ServerMsg::Snapshot(snap) if *conn == 1 => Some(snap.you.odometer),
            _ => None,
        });
        assert_eq!(mine, Some(last.progress_m));
        assert!(r.race_of(3).unwrap().0.has(third));
    }

    #[test]
    fn dropping_out_of_a_race_and_back_in() {
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        second(&mut r, &mut log);
        r.disconnect(2);
        assert!(kinds(&second(&mut r, &mut log), 2).is_empty());
        let back = r.enter(&Mode::JoinRace(code.clone()), again(2, 7), true);
        let id = back.unwrap().welcome.member_id;
        let sent = second(&mut r, &mut log);
        assert_eq!(kinds(&sent, 7)[..3], ["room", "start", "snapshot"]);
        // Away for longer than the grace: out of the race and the room.
        r.disconnect(7);
        for _ in 0..4 {
            second(&mut r, &mut log);
        }
        assert_eq!(r.member_count(), 1);
        assert!(!r.race_of(1).unwrap().0.has(id));
        assert!(view(&r, &code).racing.is_some(), "the other rides on");
        // The last one leaves: the room and its race are gone, the km saved.
        r.progress_to_save(false);
        r.act(1, RoomAction::Leave);
        assert_eq!(r.room_count(), 0);
        assert_eq!(r.progress_to_save(false).len(), 1);
    }

    #[test]
    fn whoever_joins_during_a_race_spectates_it() {
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        second(&mut r, &mut log);
        let third = join(&mut r, &code, 3);
        let table = |r: &Rooms| r.rooms[&code].run.as_ref().unwrap().start(1).race;
        // A bot of this race rides under the same number: it isn't theirs.
        assert!(table(&r).lines.iter().any(|l| l.bot && l.id == third));
        let sent = second(&mut r, &mut log);
        let to_third = || sent.iter().filter(|(conn, _)| *conn == 3).map(|(_, m)| m);
        let start = to_third().find_map(|m| match m {
            ServerMsg::RaceStart(start) => Some(start),
            _ => None,
        });
        assert_eq!(start.unwrap().rider_id, 0, "no rider of their own");
        let snap = to_third().find_map(|m| match m {
            ServerMsg::Snapshot(snap) => Some(snap),
            _ => None,
        });
        assert_eq!(snap.unwrap().race.as_ref().unwrap().lines.len(), 3);
        let m = &view(&r, &code).members[2];
        assert!(m.racing && m.spectating);

        // They see whom they pick, and come back after a drop.
        r.watch_pick(3, WatchPick::Rider(2));
        r.disconnect(3);
        second(&mut r, &mut log);
        r.enter(&Mode::JoinRace(code.clone()), again(3, 7), true)
            .unwrap();
        let sent = second(&mut r, &mut log);
        assert_eq!(kinds(&sent, 7)[..3], ["room", "start", "snapshot"]);
        assert!(sent.iter().any(|(conn, m)| matches!(m,
            ServerMsg::Snapshot(snap) if *conn == 7 && snap.you.id == 2)));

        // Going back to the room leaves the bot alone.
        r.act(7, RoomAction::QuitRace);
        second(&mut r, &mut log);
        assert!(table(&r).lines.iter().all(|l| !l.out));
        assert!(!view(&r, &code).members[2].racing);
    }

    #[test]
    fn who_sits_out_spectates_every_race_and_nobody_waits_for_them() {
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        r.act(2, RoomAction::QuitRace);
        second(&mut r, &mut log);
        // Back in the room they want to see the rest of it.
        r.act(2, RoomAction::SitOut(true));
        let sent = second(&mut r, &mut log);
        assert_eq!(kinds(&sent, 2)[..3], ["room", "start", "snapshot"]);
        r.act(1, RoomAction::QuitRace);
        second(&mut r, &mut log);

        // The next one starts without asking them, straight from the results.
        assert!(view(&r, &code).can_start());
        r.act(1, RoomAction::Start);
        let sent = second(&mut r, &mut log);
        assert_eq!(kinds(&sent, 2)[..3], ["room", "start", "snapshot"]);
        let (run, _) = r.race_of(1).unwrap();
        let lines = run.start(1).race.lines;
        assert_eq!(lines.iter().filter(|l| !l.bot).count(), 1);
        assert_eq!(run.start(2).rider_id, 0);
        r.act(1, RoomAction::QuitRace);
        r.act(2, RoomAction::QuitRace);

        // The creator may sit out too, but somebody has to ride.
        r.act(1, RoomAction::SitOut(true));
        assert!(!view(&r, &code).can_start());
        r.act(2, RoomAction::Ready(true));
        assert!(!view(&r, &code).members[1].sits_out);
        r.act(1, RoomAction::Start);
        let (run, _) = r.race_of(1).unwrap();
        assert!(run.spectates(1) && !run.spectates(2));
    }

    #[test]
    fn a_private_race_lets_nobody_new_in_once_it_is_on() {
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        r.rooms.get_mut(&code).unwrap().settings.private = true;
        second(&mut r, &mut log);
        let late = enter(&mut r, Mode::JoinRace(code.clone()), 3).unwrap_err();
        assert_eq!(late, ServerMsg::NoRoom(NoRoom::Started));
        // Who is in it gets back in after a drop.
        r.disconnect(2);
        let back = r.enter(&Mode::JoinRace(code.clone()), again(2, 7), true);
        assert!(back.is_ok());
        // Over: the code works again, for the next one.
        r.act(1, RoomAction::QuitRace);
        r.act(7, RoomAction::QuitRace);
        join(&mut r, &code, 3);
        assert!(!view(&r, &code).members[2].racing);
    }

    #[test]
    fn a_race_left_to_its_spectators_is_over() {
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        join(&mut r, &code, 3);
        second(&mut r, &mut log);
        r.act(1, RoomAction::QuitRace);
        second(&mut r, &mut log);
        assert!(view(&r, &code).racing.is_some(), "2 rides on");
        r.act(2, RoomAction::QuitRace);
        second(&mut r, &mut log);
        let v = view(&r, &code);
        assert!(v.racing.is_none() && v.members[2].racing, "at the results");
        // Nobody joining now is sent into it.
        join(&mut r, &code, 4);
        assert!(!view(&r, &code).members[3].racing);
        r.act(3, RoomAction::QuitRace);
        assert!(r.rooms[&code].run.is_none());
    }

    #[test]
    fn quitting_a_race_keeps_the_place_in_the_room() {
        let (mut r, code) = racing();
        let mut log = UnseatLog::new(20);
        second(&mut r, &mut log);
        r.act(2, RoomAction::QuitRace);
        let sent = second(&mut r, &mut log);
        assert_eq!(kinds(&sent, 2), vec!["room"]);
        assert_eq!(r.member_count(), 2);
        // Ready already, but one race at a time.
        start(&mut r);
        let v = view(&r, &code);
        assert!(v.members[1].ready && v.racing.is_some());
        r.act(1, RoomAction::QuitRace);
        assert!(view(&r, &code).can_start());
    }

    #[test]
    fn two_races_at_once_keep_apart_and_shutting_down_saves_them() {
        let (mut r, _) = racing();
        let mut log = UnseatLog::new(20);
        enter(&mut r, Mode::CreateRace, 8).unwrap();
        r.act(8, RoomAction::Start);
        let sent = second(&mut r, &mut log);
        let riders = |conn| {
            let snap = sent.iter().find_map(|(c, msg)| match msg {
                ServerMsg::Snapshot(snap) if *c == conn => Some(snap),
                _ => None,
            });
            let race = snap.unwrap().race.clone().unwrap();
            race.lines.iter().map(|l| l.id).collect::<Vec<_>>()
        };
        assert_eq!(riders(1).len(), 3);
        assert!(riders(8).iter().all(|id| *id > 2), "{:?}", riders(8));
        r.progress_to_save(false);
        assert_eq!(r.progress_to_save(true).len(), 1);
    }

    #[test]
    fn signed_in_as_somebody_else_is_somebody_else() {
        let (mut r, code) = racing();
        let back = r.enter(&Mode::JoinRace(code), again(1, 7), true).unwrap();
        assert_eq!((back.welcome.member_id, r.member_count()), (3, 3));
    }

    #[test]
    fn the_list_leaves_out_private_races() {
        let mut r = rooms();
        let code = create(&mut r);
        let list: serde_json::Value = serde_json::from_str(&r.list_json()).unwrap();
        assert_eq!(list[0]["code"], code.as_str());
        assert_eq!(list[0]["players"], 1);
        let private = RoomSettings {
            private: true,
            ..RoomSettings::default()
        };
        r.act(1, RoomAction::Settings(private));
        assert_eq!(r.list_json(), "[]");
        r.act(1, RoomAction::Settings(RoomSettings::default()));
        r.disconnect(1);
        assert_eq!(r.list_json(), "[]", "nobody is there");
    }

    /// The featured race of one 3 km lap at 10 s (ms since 1970), Ada
    /// (account 5) seated in place of horse 3.
    fn featured_race() -> FeaturedRace {
        FeaturedRace {
            id: 1,
            starts_at_ms: 10_000,
            laps: 1,
            lap_km: 3,
            seed: 7,
            horses: (0..FEATURED_HORSES).filter(|&h| h != 3).collect(),
            seats: vec![crate::featured::Seat {
                account: 5,
                horse: 3,
            }],
            stable: crate::stable::repository(),
        }
    }

    fn signed_in(conn: u64, account: i64) -> Newcomer {
        Newcomer {
            account: Some(SavedAccount {
                id: account,
                progress_m: 0.0,
                tally: Default::default(),
                place: None,
            }),
            ..newcomer(conn)
        }
    }

    /// The featured race's room, opened; its code.
    fn featured_room(r: &mut Rooms) -> String {
        r.feature(featured_race());
        r.feature(featured_race());
        assert_eq!(
            r.room_count(),
            1,
            "one room, however often it is handed over"
        );
        assert!(
            r.rooms.contains_key(&featured_code(1)),
            "the race's own code"
        );
        assert_ne!(featured_code(1), featured_code(2));
        assert_eq!(clean_code(&featured_code(77)), Some(featured_code(77)));
        let json: serde_json::Value = serde_json::from_str(&r.featured_json()).unwrap();
        json["code"].as_str().unwrap().to_string()
    }

    fn at(r: &mut Rooms, log: &mut UnseatLog, now_ms: i64) -> Vec<(u64, ServerMsg)> {
        r.tick(log, now_ms);
        sent(r)
    }

    #[test]
    fn the_featured_race_starts_on_time_with_those_who_have_a_seat() {
        let mut r = rooms();
        let mut log = UnseatLog::new(1);
        let code = featured_room(&mut r);
        assert_eq!(r.list_json(), "[]", "not among the rooms people make");
        let join = Mode::JoinRace(code.clone());
        let ada = r
            .enter(&join, signed_in(1, 5), true)
            .unwrap()
            .welcome
            .member_id;
        let bob = r
            .enter(&join, signed_in(2, 6), true)
            .unwrap()
            .welcome
            .member_id;
        r.enter(&join, newcomer(3), true).unwrap();
        let v = view(&r, &code);
        assert_eq!(v.featured.unwrap().starts_at_ms, 10_000);
        assert_eq!(v.creator, 0, "nobody's room");
        let rides: Vec<bool> = v.members.iter().map(|m| !m.sits_out).collect();
        assert_eq!(rides, vec![true, false, false], "only Ada has a seat");
        // No creator's powers, and only a seat lets you ride.
        r.act(2, RoomAction::SitOut(false));
        r.act(2, RoomAction::Ready(true));
        r.act(1, RoomAction::Start);
        let settings = RoomSettings {
            laps: 9,
            ..v.settings
        };
        r.act(1, RoomAction::Settings(settings));
        let v = view(&r, &code);
        assert!(v.members[1].sits_out && v.settings.laps == 1 && v.racing.is_none());

        // Not before its time, then whoever is there.
        at(&mut r, &mut log, 9_999);
        assert!(view(&r, &code).racing.is_none() && r.featured_started().is_empty());
        let sent = at(&mut r, &mut log, 10_000);
        assert_eq!(r.featured_started(), vec![1]);
        let run = r.rooms[&code].run.as_ref().unwrap();
        let lines = run.start(ada).race.lines;
        assert_eq!(lines.len(), FEATURED_HORSES, "always 12 horses");
        let people: Vec<u32> = lines.iter().filter(|l| !l.bot).map(|l| l.id).collect();
        assert_eq!(people, vec![ada]);
        assert_eq!(run.start(bob).rider_id, 0, "Bob watches");
        for conn in [1, 2, 3] {
            assert_eq!(kinds(&sent, conn)[..2], ["room", "start"]);
        }
        // Who comes now watches.
        let late = r
            .enter(&join, signed_in(4, 7), true)
            .unwrap()
            .welcome
            .member_id;
        assert!(r.rooms[&code].run.as_ref().unwrap().spectates(late));
    }

    #[test]
    fn who_no_longer_agrees_to_be_shown_has_no_name_in_the_featured_race() {
        let mut r = rooms();
        let mut log = UnseatLog::new(1);
        let code = featured_room(&mut r);
        let join = Mode::JoinRace(code.clone());
        let ada = |conn, shown| Newcomer {
            name: Some("Ada".into()),
            shown,
            ..signed_in(conn, 5)
        };
        r.enter(&join, ada(1, true), true).unwrap();
        r.enter(&join, newcomer(2), true).unwrap();
        let in_room = |r: &Rooms| view(r, &code).members[0].name.clone();
        assert_eq!(in_room(&r).as_deref(), Some("Ada"));
        // What the race tells Bob, who watches, about the person in it: each
        // time a name is told.
        let told = |sent: Vec<(u64, ServerMsg)>| -> Vec<Option<String>> {
            (sent.into_iter().filter(|(conn, _)| *conn == 2))
                .filter_map(|(_, msg)| match msg {
                    ServerMsg::Snapshot(s) => Some(s.names),
                    _ => None,
                })
                .flatten()
                .filter(|n| !n.bot)
                .map(|n| n.name)
                .collect()
        };
        let sent = at(&mut r, &mut log, 10_000);
        assert_eq!(told(sent), [Some("Ada".to_string())]);
        r.show(5, None);
        assert_eq!(in_room(&r), None);
        assert_eq!(told(at(&mut r, &mut log, 10_050)), [None], "told again");
        assert!(told(at(&mut r, &mut log, 10_100)).is_empty(), "once");
        r.show(6, Some("Cy".into())); // not in it: nothing happens
        assert_eq!(in_room(&r), None);
        // Agreeing again brings the name back; coming in without it doesn't.
        r.show(5, Some("Ada".into()));
        assert_eq!(in_room(&r).as_deref(), Some("Ada"));
        r.enter(&join, ada(3, false), true).unwrap();
        assert_eq!(view(&r, &code).members[2].name, None);
    }

    #[test]
    fn with_the_room_open_twice_a_seat_is_ridden_from_where_they_ride() {
        let mut r = rooms();
        let mut log = UnseatLog::new(1);
        let code = featured_room(&mut r);
        let join = Mode::JoinRace(code.clone());
        let mut enter = |conn| r.enter(&join, signed_in(conn, 5), true).unwrap();
        let watching = enter(1).welcome.member_id;
        let riding = enter(2).welcome.member_id;
        r.act(1, RoomAction::SitOut(true));
        at(&mut r, &mut log, 10_000);
        let run = r.rooms[&code].run.as_ref().unwrap();
        let lines = run.start(riding).race.lines;
        let people: Vec<u32> = lines.iter().filter(|l| !l.bot).map(|l| l.id).collect();
        assert_eq!(people, vec![riding]);
        assert!(run.spectates(watching));
    }

    #[test]
    fn a_seat_nobody_came_for_goes_back_to_the_horse() {
        let mut r = rooms();
        let mut log = UnseatLog::new(1);
        let code = featured_room(&mut r);
        r.enter(&Mode::JoinRace(code.clone()), newcomer(3), true)
            .unwrap();
        at(&mut r, &mut log, 10_000);
        let run = r.rooms[&code].run.as_ref().unwrap();
        let lines = run.start(1).race.lines;
        assert_eq!(lines.len(), FEATURED_HORSES);
        assert!(lines.iter().all(|l| l.bot));
        let names: Vec<_> = run.results().into_iter().filter_map(|l| l.name).collect();
        assert!(
            names.contains(&crate::stable::repository()[3].name),
            "{names:?}"
        );
    }

    #[test]
    fn the_featured_race_runs_to_the_end_without_anybody_and_then_closes() {
        let mut r = Rooms::new(&Config {
            reconnect_grace_s: 3.0,
            ..Config::default()
        });
        let mut log = UnseatLog::new(20);
        let code = featured_room(&mut r);
        let join = Mode::JoinRace(code.clone());
        r.enter(&join, signed_in(1, 5), true).unwrap();
        r.enter(&join, newcomer(2), true).unwrap();
        let mut now = 10_000;
        at(&mut r, &mut log, now);
        // Ada leaves, Bob stops watching: the horses race on.
        r.act(1, RoomAction::Leave);
        r.act(2, RoomAction::QuitRace);
        assert!(r.racing());
        assert!(r.hand_over().is_empty(), "the schedule opens it again");
        let mut over = Vec::new();
        let mut last = Vec::new();
        while r.room_count() > 0 {
            now += 50;
            last = at(&mut r, &mut log, now);
            over.extend(r.featured_over());
            assert!(now < 10_000 + 20 * 60_000, "the race never ends");
        }
        let FeaturedOver {
            race,
            results,
            record,
        } = &over[0];
        assert_eq!((*race, over.len()), (1, 1));
        assert!(record.is_some());
        assert_eq!(results.len(), FEATURED_HORSES);
        assert!(results[0].finish.is_some() && results[0].bot);
        let ada = results.iter().find(|l| l.account == Some(5)).unwrap();
        assert!(ada.out && !ada.bot);
        // Whoever is still there at the end is told it is over.
        assert_eq!(last, vec![(2, ServerMsg::NoRoom(NoRoom::Over))]);
        assert_eq!(r.featured_json(), "null");
    }
}
