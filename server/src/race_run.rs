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

use gallop_shared::bot::{Bot, BotLevel};
use gallop_shared::horses::{HORSE_SKILL, Horse};
use gallop_shared::protocol::{RaceStart, Snapshot};
use gallop_shared::race::{Race, RaceRules, RaceView};
use gallop_shared::rider::Input;
use gallop_shared::rng::Rng;
use gallop_shared::room::Racing;
use gallop_shared::sim::{Event, Sim};
use gallop_shared::watch::{WatchPick, Watcher};

use crate::game::{Player, SavedAccount, UnseatLog, View};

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
    race: Race,
    sim: Sim,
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
    bots: BTreeMap<u32, Bot>,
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
}

/// An AI horse of the featured race's stable on the grid (M30 B).
pub(crate) type HorseEntry = Horse;

/// Who rides the race's bots.
pub(crate) enum Bots {
    /// So many, their skill from the level (a room's race).
    Level(u32, BotLevel),
    /// These horses, in this order, under their names (the featured race).
    Horses(Vec<HorseEntry>),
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
        Self::with_bots(
            rules,
            seed,
            tick_rate,
            entries,
            Bots::Level(bots, level),
            false,
        )
    }

    /// The featured race (M30 A): the players and the stable's horses, which
    /// race on whoever leaves (see [`Race::featured`]).
    pub(crate) fn featured(
        rules: RaceRules,
        seed: u32,
        tick_rate: u32,
        entries: Vec<Entry>,
        horses: Vec<HorseEntry>,
    ) -> Self {
        Self::with_bots(rules, seed, tick_rate, entries, Bots::Horses(horses), true)
    }

    fn with_bots(
        rules: RaceRules,
        seed: u32,
        tick_rate: u32,
        mut entries: Vec<Entry>,
        bots: Bots,
        featured: bool,
    ) -> Self {
        let mut rng = Rng::new(seed as u64);
        for k in (1..entries.len()).rev() {
            entries.swap(k, rng.range_usize(0, k));
        }
        let ids: Vec<u32> = entries.iter().map(|e| e.id).collect();
        let count = match &bots {
            Bots::Level(n, _) => *n as usize,
            Bots::Horses(horses) => horses.len(),
        };
        let (race, mut sim) = Race::new(rules, seed as u64, tick_rate, &ids, count);
        let race = if featured { race.featured() } else { race };
        let mut progress = BTreeMap::new();
        for e in &entries {
            let metres = e.account.map_or(0.0, |a| a.progress_m.max(0.0));
            if let Some(i) = sim.index_of(e.id) {
                sim.riders[i].set_progress(metres);
            }
            progress.insert(e.id, metres);
        }
        let mut names: BTreeMap<u32, String> = (entries.iter())
            .filter_map(|e| Some((e.id, e.name.clone()?)))
            .collect();
        let bot_ids = sim
            .riders
            .iter()
            .map(|r| r.id)
            .filter(|id| !ids.contains(id));
        let mut numbers = BTreeMap::new();
        let bots = bot_ids
            .enumerate()
            .map(|(k, id)| {
                let seed = (seed as u64) << 32 | id as u64;
                let bot = match &bots {
                    Bots::Level(_, level) => Bot::of_level(seed, *level),
                    Bots::Horses(horses) => {
                        names.insert(id, horses[k].name.clone());
                        numbers.insert(id, horses[k].number);
                        let finish = rules.line(rules.laps);
                        Bot::horse(seed, HORSE_SKILL, horses[k].style(), finish)
                    }
                };
                (id, bot)
            })
            .collect();
        let accounts = (entries.iter())
            .filter_map(|e| Some((e.id, e.account?.id)))
            .collect();
        Self {
            bots,
            accounts,
            horses: numbers,
            view: race.view(),
            race,
            sim,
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
        self.race.is_featured()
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
            w.pick(&self.sim, pick);
        }
    }

    /// The connection dropped: the horse walks on.
    pub(crate) fn disconnect(&mut self, id: u32) {
        let tick = self.sim.tick;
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
            self.race.retire(&mut self.sim, id);
            if self.players.is_empty() && !self.race.is_featured() {
                self.race.stop();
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
        let sim = &self.sim;
        let (inputs, claims): (Vec<_>, Vec<_>) = (sim.riders.iter().enumerate())
            .map(|(i, r)| {
                if let Some(p) = self.players.get_mut(&r.id) {
                    p.next_input(r)
                } else if let Some(bot) = self.bots.get_mut(&r.id) {
                    (bot.think(sim, i), None)
                } else {
                    (Input::default(), None)
                }
            })
            .unzip();
        let ids = sim.riders.iter().map(|r| r.id);
        let (done, riding): (Vec<u32>, Vec<u32>) = ids.partition(|&id| self.race.has_finished(id));
        self.events = self.race.step(&mut self.sim, &inputs, &claims);

        self.to_count = (self.events.iter())
            .filter(|e| !done.iter().any(|&id| e.involves(id)))
            .copied()
            .collect();
        for id in riding {
            if let (Some(metres), Some(r)) = (self.progress.get_mut(&id), self.sim.rider(id)) {
                *metres = r.odometer;
            }
        }
        let view = self.race.view();
        // What changes the table other than riding along.
        let standing = |v: &RaceView| -> Vec<_> {
            let line = |l: &gallop_shared::race::RaceLine| (l.id, l.laps, l.finish.is_some());
            v.lines.iter().map(line).collect()
        };
        self.table_due |= self.sim.tick.is_multiple_of(TABLE_EVERY)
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
        let view =
            View::new(&self.sim, &self.names, &self.bots, &self.events, players).racing(&self.view);
        let riding = self.players.iter_mut().map(|(&id, p)| (id, p, true));
        let spectating = self.spectators.iter_mut().map(|(&id, p)| (id, p, false));
        let all = riding.chain(spectating);
        for (id, p, player) in all.filter(|(_, p, _)| p.away_since.is_none()) {
            let own = self.sim.index_of(id).filter(|_| player);
            let followed = own.or_else(|| {
                let watcher = self.watchers.entry(id).or_default();
                watcher.update(&self.sim);
                watcher.index(&self.sim)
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
        Some(bot.think(&self.sim, self.sim.index_of(id)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Tally;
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
        let i = r.sim.index_of(id).unwrap();
        r.sim.riders[i].teleport(line - 1.0, 0.0);
        r.sim.riders[i].set_pace(GALLOP_SPEED);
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
        assert!(run(8).bots.values().all(|b| b.skill() <= 0.3));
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
        assert!(r.race.has_finished(11));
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
        let guest = r.sim.rider(12).unwrap();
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
        let mut run = RaceRun::featured(rules, seed, RATE, vec![], stable.to_vec());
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

    /// How the strategies fare, and how often they come off their horses:
    /// `cargo test --release -p gallop-server stable_balance -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn stable_balance() {
        const RACES: usize = 240;
        let stable = crate::stable::repository();
        let lengths = crate::featured::lengths();
        // Each race: its km, the winner's time (none: nobody finished), the horses in place order,
        // the falls by cause.
        type Report = (f32, Option<f32>, Vec<u32>, BTreeMap<&'static str, u32>);
        let race = |k: usize| -> Report {
            let (laps, km) = lengths[k % lengths.len()];
            let rules = RaceRules::new(laps, km);
            let mut run = RaceRun::featured(rules, 1000 + k as u32, RATE, vec![], stable.to_vec());
            let mut falls = BTreeMap::new();
            while run.racing().is_some() {
                run.step();
                for e in &run.to_count {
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
            ((laps * km) as f32, results[0].finish, order, falls)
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
                .map(|(_, _, order, _)| {
                    1 + order.iter().position(|&n| n as usize == h + 1).unwrap()
                })
                .collect();
            println!(
                "{:>2} {:<16} {:<13} wins {:>2}  top3 {:>2}  avg place {:.1}",
                horse.number,
                horse.name,
                horse.strategy.name(),
                places.iter().filter(|&&p| p == 1).count(),
                places.iter().filter(|&&p| p <= 3).count(),
                places.iter().sum::<usize>() as f32 / RACES as f32,
            );
        }
        let km: f32 = reports.iter().map(|r| r.0).sum();
        let won: Vec<(f32, f32)> = reports.iter().filter_map(|r| Some((r.0, r.1?))).collect();
        let (won_km, secs) = won.iter().fold((0.0, 0.0), |a, r| (a.0 + r.0, a.1 + r.1));
        println!("winners: {:.1} m/s", won_km * 1000.0 / secs);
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
