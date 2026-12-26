//! A race being ridden online (M19 C): its own [`Sim`] and [`Race`], the
//! players in it with their inputs, the bots, and the snapshots they are
//! sent. Pure logic; a room ([`crate::rooms`]) owns it and steps it in the
//! same tick as the endless road.
//!
//! A rider has the id of their member in the room. Once finished (and gone
//! from the road) a player watches the others, until they go back to the
//! room. Those who chose to, and whoever joins the room during the race,
//! spectate it.

use std::collections::BTreeMap;
use std::net::IpAddr;

use gallop_horse_code::Code;
#[cfg(test)]
use gallop_shared::bot::Bot;
use gallop_shared::bot::BotLevel;
use gallop_shared::coded::Coded;
use gallop_shared::horses::Horse;
use gallop_shared::protocol::{RaceStart, Snapshot};
use gallop_shared::race::{RaceRules, RaceView};
use gallop_shared::recording::Recording;
use gallop_shared::ride::{Bots, Ride};
use gallop_shared::rider::Input;
use gallop_shared::rng::Rng;
use gallop_shared::room::Racing;
use gallop_shared::sim::Event;
use gallop_shared::watch::{WatchPick, Watcher};
use tracing::warn;

use crate::game::{Player, SavedAccount, UnseatLog, View};
use crate::summary::Summary;

/// The race's table goes out every so many ticks (a quarter second), and
/// at once when somebody finishes a lap or the race, or leaves.
const TABLE_EVERY: u64 = 5;

/// Somebody on the grid.
pub(crate) struct Entry {
    pub(crate) id: u32,
    pub(crate) name: Option<String>,
    pub(crate) account: Option<SavedAccount>,
    pub(crate) address: Option<IpAddr>,
}

pub(crate) struct RaceRun {
    ride: Ride,
    seed: u32,
    tick_rate: u32,
    /// Those who haven't gone back to the room, by rider id.
    players: BTreeMap<u32, Player>,
    /// Those who only watch, by member id. Apart from the players, as a bot
    /// may ride under the same number.
    spectators: BTreeMap<u32, Player>,
    /// The players' total metres ridden, up to their finish.
    progress: BTreeMap<u32, f64>,
    /// Whom players without a horse (any more) follow.
    watchers: BTreeMap<u32, Watcher>,
    names: BTreeMap<u32, String>,
    /// The signed-in players' accounts, by rider id, those who left too.
    accounts: BTreeMap<u32, i64>,
    /// The featured race's horses' numbers in the stable, by rider id.
    horses: BTreeMap<u32, u32>,
    /// The table as of the last tick, and what happened in it.
    view: RaceView,
    events: Vec<Event>,
    /// This tick's events that count for the players' tallies, until
    /// [`RaceRun::count`].
    to_count: Vec<Event>,
    /// Everyone is due the table.
    table_due: bool,
    /// Ticks since the race was over.
    over_for: u64,
    /// The horses that ride by code of their own (M31).
    coded: Coded,
    /// The featured race, written down as it goes, until it is over.
    log: Option<(Summary, Recording)>,
}

/// What is kept of a featured race beside its results (M36).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RaceRecord {
    /// How it went, as JSON ([`Summary`]).
    pub(crate) summary: String,
    /// To ride it again: a [`Recording`], packed.
    pub(crate) recording: Vec<u8>,
}

impl RaceRun {
    /// Everyone on the grid, the players in random order ahead of the bots.
    pub(crate) fn new(
        rules: RaceRules,
        seed: u32,
        tick_rate: u32,
        entries: Vec<Entry>,
        bots: u32,
        level: BotLevel,
    ) -> Self {
        let bots = Bots::Level(bots, level);
        Self::with_bots(rules, seed, tick_rate, entries, bots, |_| None)
    }

    /// The featured race (M30 A): the players and the stable's horses, which
    /// race on whoever leaves (see [`Race::featured`]). A horse for whose
    /// number `code_of` has code rides by it, the others by their prebuilt
    /// strategies.
    pub(crate) fn featured(
        rules: RaceRules,
        seed: u32,
        tick_rate: u32,
        entries: Vec<Entry>,
        horses: Vec<Horse>,
        code_of: impl Fn(u32) -> Option<Code>,
    ) -> Self {
        let horses = Bots::Horses(horses);
        Self::with_bots(rules, seed, tick_rate, entries, horses, code_of)
    }

    fn with_bots(
        rules: RaceRules,
        seed: u32,
        tick_rate: u32,
        mut entries: Vec<Entry>,
        bots: Bots,
        code_of: impl Fn(u32) -> Option<Code>,
    ) -> Self {
        let mut rng = Rng::new(seed as u64);
        for k in (1..entries.len()).rev() {
            entries.swap(k, rng.range_usize(0, k));
        }
        let ids: Vec<u32> = entries.iter().map(|e| e.id).collect();
        let mut ride = Ride::new(rules, seed, tick_rate, &ids, &bots);
        let mut progress = BTreeMap::new();
        for e in &entries {
            let metres = e.account.map_or(0.0, |a| a.progress_m.max(0.0));
            if let Some(i) = ride.sim.index_of(e.id) {
                ride.sim.riders[i].set_progress(metres);
            }
            progress.insert(e.id, metres);
        }
        let mut names: BTreeMap<u32, String> = (entries.iter())
            .filter_map(|e| Some((e.id, e.name.clone()?)))
            .collect();
        let mut numbers = BTreeMap::new();
        let mut log = None;
        let mut coded = Vec::new();
        if let Bots::Horses(horses) = bots {
            let of: BTreeMap<u32, &Horse> = ride.bots.keys().copied().zip(&horses).collect();
            for (&id, horse) in &of {
                names.insert(id, horse.name.clone());
                numbers.insert(id, horse.number);
                coded.extend(code_of(horse.number).map(|code| (id, code)));
            }
            let grid = ride.sim.riders.iter().map(|r| r.id);
            let mut summary = Summary::new(rules, seed, grid.map(|id| (id, of.get(&id).copied())));
            let mut recording = Recording::new(rules, seed, tick_rate, &ids, horses);
            for &(id, _) in &coded {
                summary.rides_by_code(id);
            }
            recording.by_code(coded.iter().map(|&(id, _)| id));
            log = Some((summary, recording));
        }
        let accounts = (entries.iter())
            .filter_map(|e| Some((e.id, e.account?.id)))
            .collect();
        Self {
            accounts,
            horses: numbers,
            coded: Coded::new(seed, &ride.sim, coded),
            view: ride.race.view(),
            ride,
            seed,
            tick_rate,
            progress,
            spectators: BTreeMap::new(),
            watchers: BTreeMap::new(),
            names,
            players: entries
                .iter()
                .map(|e| (e.id, Player::new(e.account, e.address)))
                .collect(),
            events: Vec::new(),
            to_count: Vec::new(),
            table_due: true,
            over_for: 0,
            log,
        }
    }

    /// The player with this account goes by `name` from now on; everyone is
    /// told again.
    pub(crate) fn rename(&mut self, account: i64, name: Option<String>) {
        let theirs = self.accounts.iter().find(|&(_, &a)| a == account);
        let Some((&id, _)) = theirs else { return };
        match name {
            Some(n) => self.names.insert(id, n),
            None => self.names.remove(&id),
        };
        for p in self
            .players
            .values_mut()
            .chain(self.spectators.values_mut())
        {
            p.told.remove(&id);
        }
    }

    /// This member spectates the race.
    pub(crate) fn spectate(&mut self, id: u32) {
        self.spectators.insert(id, Player::default());
    }

    /// What a client needs to ride in this race, or to spectate it.
    pub(crate) fn start(&self, id: u32) -> RaceStart {
        RaceStart {
            seed: self.seed,
            tick_rate: self.tick_rate,
            rider_id: if self.spectates(id) { 0 } else { id },
            race: self.view.clone(),
        }
    }

    /// Is this member still in the race (riding or watching)?
    pub(crate) fn has(&self, id: u32) -> bool {
        self.players.contains_key(&id) || self.spectates(id)
    }

    /// Does this member only watch?
    pub(crate) fn spectates(&self, id: u32) -> bool {
        self.spectators.contains_key(&id)
    }

    /// Has everyone gone back to the room?
    pub(crate) fn is_empty(&self) -> bool {
        self.players.is_empty() && self.spectators.is_empty()
    }

    /// The player or spectator with this member id.
    fn member(&mut self, id: u32) -> Option<&mut Player> {
        let spectator = self.spectators.get_mut(&id);
        self.players.get_mut(&id).or(spectator)
    }

    /// Is this the featured race?
    pub(crate) fn is_featured(&self) -> bool {
        self.ride.race.is_featured()
    }

    /// Everyone who started, in race order: their name (none: a guest
    /// without one), whether a bot rode, their account, their time (none:
    /// not finished) and whether they left. For the featured race's results.
    pub(crate) fn results(&self) -> Vec<ResultLine> {
        let line = |l: &gallop_shared::race::RaceLine| ResultLine {
            name: self.names.get(&l.id).cloned(),
            bot: l.bot,
            horse: self.horses.get(&l.id).copied(),
            account: self.accounts.get(&l.id).copied(),
            finish: l.finish,
            out: l.out,
        };
        self.view.lines.iter().map(line).collect()
    }

    /// The featured race is over: what is kept of it beside the results
    /// (`None`: another race, or already taken).
    pub(crate) fn record(&mut self) -> Option<RaceRecord> {
        let (summary, recording) = self.log.take()?;
        Some(RaceRecord {
            summary: summary.json(&self.ride.race),
            recording: recording.to_bytes(),
        })
    }

    /// How far the race is; `None` once it is over.
    pub(crate) fn racing(&self) -> Option<Racing> {
        (!self.view.over).then(|| Racing {
            laps_done: self.view.lines.iter().map(|l| l.laps).max().unwrap_or(0),
            laps: self.view.rules.laps,
        })
    }

    /// Seconds since the race was over.
    pub(crate) fn over_for(&self) -> f32 {
        self.over_for as f32 / self.tick_rate.max(1) as f32
    }

    /// A player's account with the km, knock-offs and falls of this race
    /// added (`None`: a guest, or not in the race).
    pub(crate) fn account(&self, id: u32, before: SavedAccount) -> Option<SavedAccount> {
        let p = self.players.get(&id)?;
        (p.account == Some(before.id)).then(|| SavedAccount {
            progress_m: self.progress[&id].max(before.progress_m),
            tally: p.tally.max(before.tally),
            ..before
        })
    }

    pub(crate) fn queue_input(&mut self, id: u32, seq: u32, input: Input, target: u32) {
        if let Some(p) = self.players.get_mut(&id) {
            p.queue_input(seq, input, target);
        }
    }

    /// A player who watches picks whom to follow.
    pub(crate) fn pick(&mut self, id: u32, pick: WatchPick) {
        if let Some(w) = self.watchers.get_mut(&id) {
            w.pick(&self.ride.sim, pick);
        }
    }

    /// The connection dropped: the horse walks on.
    pub(crate) fn disconnect(&mut self, id: u32) {
        let tick = self.ride.sim.tick;
        if let Some(p) = self.member(id) {
            p.disconnect(tick);
        }
    }

    pub(crate) fn reconnect(&mut self, id: u32) {
        if let Some(p) = self.member(id) {
            p.reconnect();
        }
    }

    /// A player is out of the race: their horse goes, and unless they
    /// finished they are listed as not finished. Once the last player has
    /// gone the race is over, for its spectators too (but the featured race
    /// is its horses' own). A spectator just goes.
    pub(crate) fn retire(&mut self, id: u32) {
        if self.players.remove(&id).is_some() {
            if let Some((_, recording)) = &mut self.log {
                recording.leave(self.ride.sim.tick, id);
            }
            self.ride.retire(id);
            if self.players.is_empty() && !self.ride.race.is_featured() {
                self.ride.race.stop();
            }
            self.table_due = true;
        }
        self.spectators.remove(&id);
        self.watchers.remove(&id);
    }

    /// The race moves on a tick: inputs, bots, the sim, the table. It
    /// touches nothing outside this race, so races can step side by side
    /// ([`step_all`]).
    pub(crate) fn step(&mut self) {
        let ids = self.ride.sim.riders.iter().map(|r| r.id);
        let race = &self.ride.race;
        let (done, riding): (Vec<u32>, Vec<u32>) = ids.partition(|&id| race.has_finished(id));
        let (answers, crashes) = self.coded.answers(&self.ride);
        for crash in crashes {
            let horse = self.horses.get(&crash.id);
            warn!(horse, why = %crash.why, "a horse's code crashed, its prebuilt strategy rides on");
            if let Some((summary, _)) = &mut self.log {
                summary.code_crashed(&crash, self.view.time);
            }
        }
        self.events = self.ride.step(|r| {
            let pressed = match self.players.get_mut(&r.id) {
                Some(player) => player.next_input(r),
                None => (*answers.get(&r.id)?, None),
            };
            if let Some((_, recording)) = &mut self.log {
                recording.press(r.id, pressed);
            }
            Some(pressed)
        });
        self.to_count = (self.events.iter())
            .filter(|e| !done.iter().any(|&id| e.involves(id)))
            .copied()
            .collect();
        for id in riding {
            if let (Some(metres), Some(r)) = (self.progress.get_mut(&id), self.ride.sim.rider(id)) {
                *metres = r.odometer;
            }
        }
        let view = self.ride.race.view();
        if let Some((summary, _)) = &mut self.log {
            summary.step(&view, &self.to_count);
        }
        // What changes the table other than riding along.
        let standing = |v: &RaceView| -> Vec<_> {
            let line = |l: &gallop_shared::race::RaceLine| (l.id, l.laps, l.finish.is_some());
            v.lines.iter().map(line).collect()
        };
        self.table_due |= self.ride.sim.tick.is_multiple_of(TABLE_EVERY)
            || view.over != self.view.over
            || standing(&view) != standing(&self.view);
        self.over_for += view.over as u64;
        self.view = view;
    }

    /// The knock-offs and falls of the last [`RaceRun::step`] go into the
    /// players' tallies. `log` is shared by every road, so this goes race
    /// after race, in the same order every time.
    pub(crate) fn count(&mut self, log: &mut UnseatLog) {
        log.count(&std::mem::take(&mut self.to_count), &mut self.players);
    }

    /// Sends every connected player and spectator their snapshot of this tick with
    /// `send(id, snapshot)`, which says whether it went out. Those
    /// without a horse (any more) get the rider they follow.
    pub(crate) fn snapshots(&mut self, mut send: impl FnMut(u32, Snapshot) -> bool) {
        let players = self.players.len();
        let view = View::new(
            &self.ride.sim,
            &self.names,
            &self.ride.bots,
            &self.events,
            players,
        )
        .racing(&self.view);
        let riding = self.players.iter_mut().map(|(&id, p)| (id, p, true));
        let spectating = self.spectators.iter_mut().map(|(&id, p)| (id, p, false));
        let all = riding.chain(spectating);
        for (id, p, player) in all.filter(|(_, p, _)| p.away_since.is_none()) {
            let own = self.ride.sim.index_of(id).filter(|_| player);
            let followed = own.or_else(|| {
                let watcher = self.watchers.entry(id).or_default();
                watcher.update(&self.ride.sim);
                watcher.index(&self.ride.sim)
            });
            let Some(i) = followed else { continue };
            let first = p.told.is_empty();
            let mut snap = view.snapshot(i, (p.ack, p.waiting), &mut p.told, own.is_none());
            if self.table_due || first {
                snap.race = Some(self.view.clone());
            }
            if !send(id, snap) {
                // The names and the table in it are still to be told.
                p.told.clear();
            }
        }
        self.table_due = false;
    }
}

/// One rider in a race's results.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResultLine {
    pub(crate) name: Option<String>,
    pub(crate) bot: bool,
    /// The horse's number in the stable (M30 B).
    pub(crate) horse: Option<u32>,
    pub(crate) account: Option<i64>,
    pub(crate) finish: Option<f32>,
    pub(crate) out: bool,
}

/// Steps each race a tick (M27 E); with more than one and `threads` above
/// one, side by side on up to `threads` threads. Each race touches only
/// itself, so the result is the same as stepping them one after the other.
pub(crate) fn step_all(runs: &mut [&mut RaceRun], threads: usize) {
    if threads < 2 || runs.len() < 2 {
        runs.iter_mut().for_each(|r| r.step());
        return;
    }
    let per = runs.len().div_ceil(threads);
    // A race that panics ends the scope with the same panic, as before.
    std::thread::scope(|scope| {
        for some in runs.chunks_mut(per) {
            scope.spawn(move || some.iter_mut().for_each(|r| r.step()));
        }
    });
}

#[cfg(test)]
impl RaceRun {
    /// One tick. Knock-offs and falls count up to a rider's finish, in the
    /// same `log` as on the endless road.
    pub(crate) fn tick(&mut self, log: &mut UnseatLog) {
        self.step();
        self.count(log);
    }

    /// What a bot would do in rider `id`'s place.
    pub(crate) fn bot_input(&self, id: u32, bot: &mut Bot) -> Option<Input> {
        Some(bot.think(&self.ride.sim, self.ride.sim.index_of(id)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Tally;
    use gallop_horse_api::{Answer, Memory, View};
    use gallop_horse_code::EXAMPLE;
    use gallop_shared::tuning::{GALLOP_SPEED, RACE_COUNTDOWN, RACE_ROLL_OUT};

    const RATE: u32 = 20;

    fn entry(id: u32, account: Option<SavedAccount>) -> Entry {
        Entry {
            id,
            name: (id == 11).then(|| "Ada".to_string()),
            account,
            address: None,
        }
    }

    /// Ada (11, signed in with 1 km) and a guest (12), with `bots`.
    fn run(bots: u32) -> RaceRun {
        let ada = SavedAccount {
            id: 5,
            progress_m: 1_000.0,
            tally: Tally::default(),
            place: None,
        };
        let entries = vec![entry(11, Some(ada)), entry(12, None)];
        RaceRun::new(RaceRules::new(1, 3), 5, RATE, entries, bots, BotLevel::Easy)
    }

    /// M27 E: races stepped side by side end up as stepped one after the
    /// other: the same snapshots, tallies and progress.
    #[test]
    fn races_side_by_side_go_as_one_after_the_other() {
        let races = || -> Vec<RaceRun> {
            (0..5)
                .map(|k| {
                    let ada = SavedAccount {
                        id: 5 + k as i64,
                        progress_m: 0.0,
                        tally: Tally::default(),
                        place: None,
                    };
                    let entries = vec![entry(11, Some(ada)), entry(12, None)];
                    let rules = RaceRules::new(2, 3);
                    RaceRun::new(rules, 40 + k, RATE, entries, 4, BotLevel::Hard)
                })
                .collect()
        };
        let ride = |threads: usize| -> String {
            let mut runs = races();
            let mut log = UnseatLog::new(RATE);
            let mut sent = String::new();
            for _ in 0..40 * RATE {
                let mut all: Vec<&mut RaceRun> = runs.iter_mut().collect();
                step_all(&mut all, threads);
                for r in &mut runs {
                    r.count(&mut log);
                    r.snapshots(|id, snap| {
                        sent += &format!("{id} {snap:?}\n");
                        true
                    });
                }
            }
            for r in &runs {
                let tallies: Vec<_> = r.players.values().map(|p| p.tally).collect();
                sent += &format!("{tallies:?} {:?}\n", r.progress);
            }
            sent
        };
        let one_by_one = ride(1);
        assert!(
            one_by_one.contains("Unseat"),
            "the riders kick each other off"
        );
        assert!(one_by_one == ride(3), "races on threads went otherwise");
    }

    fn secs(r: &mut RaceRun, s: f32) -> BTreeMap<u32, Vec<Snapshot>> {
        let mut log = UnseatLog::new(RATE);
        let mut sent: BTreeMap<u32, Vec<Snapshot>> = BTreeMap::new();
        for _ in 0..(s * RATE as f32) as u32 {
            r.tick(&mut log);
            r.snapshots(|id, snap| {
                sent.entry(id).or_default().push(snap);
                true
            });
        }
        sent
    }

    fn near_finish(r: &mut RaceRun, id: u32) {
        let line = r.view.rules.line(1);
        let i = r.ride.sim.index_of(id).unwrap();
        r.ride.sim.riders[i].teleport(line - 1.0, 0.0);
        r.ride.sim.riders[i].set_pace(GALLOP_SPEED);
    }

    #[test]
    fn everyone_hears_all_names_at_once_and_the_table_now_and_then() {
        let mut r = run(2);
        let sent = secs(&mut r, 1.0);
        for snaps in sent.values() {
            let names = &snaps[0].names;
            assert_eq!(names.len(), 4, "everyone in the results");
            assert_eq!(names.iter().filter(|n| n.bot).count(), 2);
            assert!(snaps[0].race.is_some());
            assert!(snaps[1..].iter().all(|s| s.names.is_empty()));
            let tables = snaps.iter().filter(|s| s.race.is_some()).count();
            assert!((4..=6).contains(&tables), "{tables}");
            assert!(snaps[0].standings.first.is_none());
        }
    }

    #[test]
    fn bots_are_of_the_level_picked() {
        assert!(run(8).ride.bots.values().all(|b| b.skill() <= 0.3));
    }

    #[test]
    fn a_snapshot_that_did_not_go_out_is_made_up_for() {
        let mut r = run(0);
        r.tick(&mut UnseatLog::new(RATE));
        r.snapshots(|_, _| false);
        let sent = secs(&mut r, 0.05);
        assert_eq!(sent[&11][0].names.len(), 2);
        assert!(sent[&11][0].race.is_some());
    }

    #[test]
    fn km_count_up_to_the_finish_and_then_you_watch() {
        let mut r = run(1);
        secs(&mut r, RACE_COUNTDOWN + 1.0);
        near_finish(&mut r, 11);
        secs(&mut r, 0.2);
        assert!(r.ride.race.has_finished(11));
        let before = SavedAccount {
            id: 5,
            progress_m: 1_000.0,
            tally: Tally::default(),
            place: Some(0.5),
        };
        let after = r.account(11, before).unwrap();
        assert!(after.progress_m > 1_000.0 && after.progress_m < 1_050.0);
        assert_eq!(r.account(12, before), None, "a guest");
        let sent = secs(&mut r, RACE_ROLL_OUT + 0.5);
        assert_eq!(r.account(11, before), Some(after), "the roll-out is free");
        // Ada's horse is gone: they follow the one furthest along.
        let last = sent[&11].last().unwrap();
        assert_ne!(last.you.id, 11);
        assert_eq!(sent[&12].last().unwrap().you.id, 12);
        let other = if last.you.id == 12 { 13 } else { 12 };
        r.pick(11, WatchPick::Rider(other));
        assert_eq!(secs(&mut r, 0.05)[&11][0].you.id, other);
    }

    #[test]
    fn a_dropped_rider_walks_on_and_a_retired_one_is_gone() {
        let mut r = run(0);
        secs(&mut r, RACE_COUNTDOWN + 3.0);
        r.disconnect(12);
        assert!(!secs(&mut r, 5.0).contains_key(&12));
        let guest = r.ride.sim.rider(12).unwrap();
        assert!(guest.speed < GALLOP_SPEED / 2.0, "{}", guest.speed);
        r.reconnect(12);
        assert_eq!(secs(&mut r, 0.05)[&12][0].names.len(), 2);
        r.retire(12);
        let sent = secs(&mut r, 0.05);
        assert!(!r.has(12) && !sent.contains_key(&12));
        let table = sent[&11][0].race.clone().unwrap();
        assert!(table.lines[1].out && table.lines[1].id == 12);
    }

    /// The featured race of the repository's 12 horses on `seed`, to its end:
    /// the horses' numbers in place order, and the winner's time.
    fn horses_race(rules: RaceRules, seed: u32) -> (Vec<u32>, f32) {
        let stable = crate::stable::repository();
        let mut run = RaceRun::featured(rules, seed, RATE, vec![], stable.to_vec(), |_| None);
        while run.racing().is_some() {
            run.step();
        }
        let results = run.results();
        let order = results.iter().map(|l| l.horse.unwrap()).collect();
        (order, results[0].finish.unwrap())
    }

    #[test]
    fn the_same_featured_race_twice_is_the_same() {
        let rules = RaceRules::new(1, 3);
        let (order, time) = horses_race(rules, 8);
        assert_eq!(order.len(), 12, "all 12 horses, by number");
        assert_eq!(horses_race(rules, 8), (order.clone(), time));
        assert_ne!(
            horses_race(rules, 9).0,
            order,
            "another track, another race"
        );
    }

    /// A featured race with Ada (11) and a guest (12) in it, their lines
    /// shaky: Ada far down the endless road already, the guest gone after
    /// 70 s. The horses ride by code as `code_of` says. Returns what happened in every tick, and the race once over.
    fn featured_with_people(code_of: impl Fn(u32) -> Option<Code>) -> (Vec<Vec<Event>>, RaceRun) {
        let ada = SavedAccount {
            id: 987_654,
            progress_m: 5_000_000.0,
            tally: Tally::default(),
            place: None,
        };
        let entries = vec![entry(11, Some(ada)), entry(12, None)];
        let horses = crate::stable::repository()[..10].to_vec();
        let mut run = RaceRun::featured(RaceRules::new(2, 3), 7, RATE, entries, horses, code_of);
        let mut riders = BTreeMap::from([(11, Bot::new(1)), (12, Bot::new(2))]);
        let (mut log, mut all) = (UnseatLog::new(RATE), Vec::new());
        for tick in 0..u32::MAX {
            for (&id, bot) in &mut riders {
                let Some(mut input) = run.bot_input(id, bot) else {
                    continue;
                };
                // A kick now and then at somebody close, as on their screen.
                let sim = &run.ride.sim;
                let i = sim.index_of(id).unwrap();
                let near = sim.kick_target(i, sim.kick_aim(i, input.steer()), false);
                input.buttons |= near.map_or(0, |_| Input::KICK);
                let target = near.map_or(0, |j| sim.riders[j].id);
                // Some come three ticks late, some never.
                if !(tick / 40 + id).is_multiple_of(5) {
                    run.queue_input(id, (tick + 1).saturating_sub(tick / 60 % 4), input, target);
                }
            }
            match tick {
                600 => run.disconnect(11),
                700 => run.reconnect(11),
                1400 => {
                    riders.remove(&12);
                    run.retire(12);
                }
                _ => {}
            }
            run.tick(&mut log);
            all.push(run.events.clone());
            if run.racing().is_none() {
                break;
            }
        }
        (all, run)
    }

    /// Code for four horses of the stable: two good ones, one that crashes
    /// 30 s into the race and one that answers nonsense.
    fn some_code(number: u32) -> Option<Code> {
        fn crashes(v: &View, memory: &mut Memory) -> Answer {
            assert!(v.race.time < 30.0, "out of ideas");
            EXAMPLE(v, memory)
        }
        fn nonsense(v: &View, _: &mut Memory) -> Answer {
            Answer {
                steer: f32::NAN,
                jump: v.dice[0] < 0.5,
                ..Answer::default()
            }
        }
        match number {
            1 | 4 => Some(EXAMPLE),
            2 => Some(crashes),
            3 => Some(nonsense),
            _ => None,
        }
    }

    /// Its recording goes the same way again, tick by tick; returns its size.
    fn rides_again(events: &[Vec<Event>], run: &mut RaceRun) -> usize {
        let record = run.record().unwrap();
        assert_eq!(run.record(), None, "taken once");
        let recording = Recording::from_bytes(&record.recording).unwrap();
        let mut again = recording.replay();
        for (tick, went) in events.iter().enumerate() {
            assert!(!again.ride.race.over());
            assert_eq!(&again.step(), went, "tick {tick}");
        }
        assert_eq!(again.ride.race.view(), run.view);
        assert!(again.ride.race.over());
        record.recording.len()
    }

    #[test]
    fn a_featured_race_recorded_rides_again_as_it_went() {
        let (events, mut run) = featured_with_people(|_| None);
        let by_ada = |e: &&Event| matches!(e, Event::Unseat { by: 11, .. });
        assert!(events.iter().flatten().filter(by_ada).count() > 0);
        rides_again(&events, &mut run);
        assert!(run.view.lines.iter().any(|l| l.id == 12 && l.out));
    }

    #[test]
    fn a_race_with_coded_horses_rides_again_without_their_code() {
        let (events, mut run) = featured_with_people(some_code);
        let (_, prebuilt) = featured_with_people(|_| None);
        assert_ne!(
            run.results(),
            prebuilt.results(),
            "the code makes no difference"
        );
        for l in run
            .results()
            .iter()
            .filter(|l| l.horse.is_some_and(|h| h != 3))
        {
            assert!(l.finish.is_some(), "{l:?}");
        }
        let summary = run.log.as_ref().unwrap().0.clone().json(&run.ride.race);
        let summary: serde_json::Value = serde_json::from_str(&summary).unwrap();
        for r in summary["runners"].as_array().unwrap() {
            let number = r["horse"]["number"].as_u64();
            let by_code = number.is_some_and(|n| n <= 4);
            assert_eq!(r["by_code"].as_bool(), by_code.then_some(true));
            let crash = &r["code_crashed"];
            assert_eq!(crash.is_null(), number != Some(2), "{crash}");
            if number == Some(2) {
                assert!((crash["t"].as_f64().unwrap() - 30.0).abs() < 0.1, "{crash}");
                assert!(crash["why"].as_str().unwrap().contains("out of ideas"));
            }
        }
        let size = rides_again(&events, &mut run);
        println!("the recording of 6 km with 4 coded horses and 2 people: {size} bytes");
    }

    #[test]
    fn the_summary_adds_up_with_the_results_and_names_nobody() {
        let (events, mut run) = featured_with_people(|_| None);
        let results = run.results();
        let record = run.record().unwrap();
        assert!(record.summary.len() < 12_000, "{}", record.summary.len());
        for secret in ["Ada", "987654"] {
            assert!(!record.summary.contains(secret), "{secret} is in it");
        }
        let s: serde_json::Value = serde_json::from_str(&record.summary).unwrap();
        let list = |v: &serde_json::Value| v.as_array().unwrap().clone();
        let sum = |v: &serde_json::Value| -> u64 {
            let counts = v.as_object().unwrap().values();
            counts.map(|n| n.as_u64().unwrap()).sum()
        };
        let runners = list(&s["runners"]);
        assert_eq!(runners.len(), results.len());
        for (k, (r, l)) in runners.iter().zip(&results).enumerate() {
            assert_eq!(r["place"], k + 1);
            assert_eq!(r["horse"]["number"].as_u64(), l.horse.map(|h| h as u64));
            assert_eq!(r["horse"].is_null(), !l.bot);
            assert_eq!(r["left"], l.out);
            assert_eq!(r["finish_s"].is_null(), l.finish.is_none());
            if let Some(t) = l.finish {
                let laps: f64 = list(&r["laps_s"]).iter().filter_map(|t| t.as_f64()).sum();
                assert!((laps - t as f64).abs() < 0.03, "{laps} {t}");
                assert_eq!(list(&r["place_at_km"]).len(), 5);
            }
        }
        // Each km was passed by a first, a second, ... rider.
        let mut at_3: Vec<u64> = (runners.iter())
            .filter_map(|r| r["place_at_km"][2].as_u64())
            .collect();
        at_3.sort_unstable();
        assert_eq!(at_3, (1..=at_3.len() as u64).collect::<Vec<_>>());
        // The knock-offs, but not of riders past the finish.
        let offs = list(&s["knock_offs"]);
        let all = (events.iter().flatten()).filter(|e| matches!(e, Event::Unseat { .. }));
        assert!(!offs.is_empty() && offs.len() <= all.count());
        let made = runners.iter().map(|r| r["knocked_off"].as_u64().unwrap());
        assert_eq!(made.sum::<u64>(), offs.len() as u64);
        let falls: u64 = runners.iter().map(|r| sum(&r["falls"])).sum();
        assert!(falls >= offs.len() as u64);
        // From the start to the finish, in order.
        let moments = list(&s["highlights"]);
        assert_eq!(moments[0]["kind"], "start");
        assert_eq!(moments.last().unwrap()["kind"], "finish");
        assert_eq!(moments.last().unwrap()["riders"][0], runners[0]["id"]);
        assert!(moments.is_sorted_by_key(|m| m["t"].as_f64().unwrap()));
        println!("{}\n{} bytes", record.summary, record.recording.len());
    }

    /// How the strategies fare, and how often they come off their horses:
    /// `cargo test --release -p gallop-server stable_balance -- --ignored --nocapture`.
    /// With `CODED=1,7` in front, horses 1 and 7 ride by the example code
    /// (M31 A).
    #[test]
    #[ignore]
    fn stable_balance() {
        const RACES: usize = 240;
        let coded = std::env::var("CODED").unwrap_or_default();
        let coded: Vec<u32> = coded.split(',').filter_map(|n| n.parse().ok()).collect();
        let code_of = |n| coded.contains(&n).then_some(EXAMPLE);
        let stable = crate::stable::repository();
        let lengths = crate::featured::lengths();
        // Each race: its km, the winner's time (none: nobody finished), the horses in place order,
        // the falls by cause, whom trees, boulders and cattle threw, the recording's bytes.
        type Falls = BTreeMap<&'static str, u32>;
        type Report = (f32, Option<f32>, Vec<u32>, Falls, Vec<u32>, usize);
        let race = |k: usize| -> Report {
            let (laps, km) = lengths[k % lengths.len()];
            let rules = RaceRules::new(laps, km);
            let mut run = RaceRun::featured(
                rules,
                1000 + k as u32,
                RATE,
                vec![],
                stable.to_vec(),
                code_of,
            );
            let (mut falls, mut thrown_by_hazards) = (BTreeMap::new(), Vec::new());
            while run.racing().is_some() {
                run.step();
                for e in &run.to_count {
                    if let Event::HazardHit { rider, thrown, .. } = e
                        && *thrown
                    {
                        thrown_by_hazards.push(run.horses[rider]);
                    }
                    let cause = match e {
                        Event::Unseat { .. } => "knocked off",
                        Event::FellOffRoad { .. } => "off the road",
                        Event::HitRock { thrown: true, .. } => "rock",
                        Event::HazardHit { thrown: true, .. } => "hazard",
                        Event::FellInGap { .. } => "bridge",
                        Event::Slipped { .. } => "slipped in mud",
                        _ => continue,
                    };
                    *falls.entry(cause).or_default() += 1;
                }
            }
            let results = run.results();
            let order = results.iter().map(|l| l.horse.unwrap()).collect();
            let (km, first) = ((laps * km) as f32, results[0].finish);
            let bytes = run.record().unwrap().recording.len();
            (km, first, order, falls, thrown_by_hazards, bytes)
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let reports: Vec<Report> = std::thread::scope(|scope| {
            let race = &race;
            let work: Vec<_> = (0..threads)
                .map(|t| {
                    scope.spawn(move || (t..RACES).step_by(threads).map(race).collect::<Vec<_>>())
                })
                .collect();
            work.into_iter().flat_map(|w| w.join().unwrap()).collect()
        });

        for (h, horse) in stable.iter().enumerate() {
            let places: Vec<usize> = (reports.iter())
                .map(|r| &r.2)
                .map(|order| 1 + order.iter().position(|&n| n as usize == h + 1).unwrap())
                .collect();
            println!(
                "{:>2} {:<16} {:<13} wins {:>2}  top3 {:>2}  avg place {:.1}  thrown by hazards {}",
                horse.number,
                horse.name,
                horse.strategy.name(),
                places.iter().filter(|&&p| p == 1).count(),
                places.iter().filter(|&&p| p <= 3).count(),
                places.iter().sum::<usize>() as f32 / RACES as f32,
                (reports.iter().flat_map(|r| &r.4))
                    .filter(|&&n| n == horse.number)
                    .count(),
            );
        }
        let km: f32 = reports.iter().map(|r| r.0).sum();
        let won: Vec<(f32, f32)> = reports.iter().filter_map(|r| Some((r.0, r.1?))).collect();
        let (won_km, secs) = won.iter().fold((0.0, 0.0), |a, r| (a.0 + r.0, a.1 + r.1));
        println!("winners: {:.1} m/s", won_km * 1000.0 / secs);
        println!(
            "recordings: {:.1} KB for 10 km",
            reports.iter().map(|r| r.5).sum::<usize>() as f32 / km / 100.0
        );
        println!("races nobody finished: {} of {RACES}", RACES - won.len());
        let mut falls = BTreeMap::new();
        for (cause, n) in reports.iter().flat_map(|r| &r.3) {
            *falls.entry(cause).or_insert(0) += n;
        }
        for (cause, n) in falls {
            println!(
                "{cause}: {:.2} per horse in 10 km",
                n as f32 / (km * 12.0) * 10.0
            );
        }
    }
}
