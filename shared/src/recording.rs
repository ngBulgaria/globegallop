//! A featured race written down so it can be ridden again (M36): its track,
//! its field, and what the people in it pressed. Everything else follows from
//! that, as the game is deterministic; without people it is next to nothing.
//!
//! A horse that rides by code of its own (M31) is written down like a person,
//! by what it pressed: the race rides again without the code.
//!
//! It only goes the same way in a game that rides the same: a recording is
//! kept with the [`RIDING`](crate::golden::RIDING) it was made under.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::horses::Horse;
use crate::race::{RaceRules, RaceView, countdown_ticks};
use crate::ride::{Bots, Pressed, Ride};
use crate::rider::Input;
use crate::sim::Event;

/// The same thing pressed for some ticks on end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Held {
    ticks: u32,
    input: Input,
    kicked: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    rules: RaceRules,
    seed: u32,
    tick_rate: u32,
    /// The people's rider ids in grid order, each with what their rider was
    /// given in every tick it was on the road.
    people: Vec<(u32, Vec<Held>)>,
    /// The horses behind them on the grid, as they were that day.
    horses: Vec<Horse>,
    /// Who left the race, and before which tick.
    left: Vec<(u32, u32)>,
    /// What the horses that rode by code pressed, until they finished (or
    /// their code crashed: then their prebuilt strategy rides on). Packed
    /// behind the rest, and only if there are any.
    #[serde(skip)]
    coded: Vec<(u32, Vec<Held>)>,
}

impl Recording {
    /// Of a race that is about to start.
    pub fn new(
        rules: RaceRules,
        seed: u32,
        tick_rate: u32,
        people: &[u32],
        horses: Vec<Horse>,
    ) -> Self {
        Self {
            rules,
            seed,
            tick_rate,
            people: people.iter().map(|&id| (id, Vec::new())).collect(),
            horses,
            left: Vec::new(),
            coded: Vec::new(),
        }
    }

    /// These riders among the horses ride by code.
    pub fn by_code(&mut self, ids: impl IntoIterator<Item = u32>) {
        self.coded = ids.into_iter().map(|id| (id, Vec::new())).collect();
    }

    /// A person's rider, or a horse that rides by code, was given this for
    /// the next tick.
    pub fn press(&mut self, id: u32, (input, kicked): Pressed) {
        let mut all = self.people.iter_mut().chain(&mut self.coded);
        let Some((_, held)) = all.find(|(who, _)| *who == id) else {
            return;
        };
        match held.last_mut() {
            Some(h) if (h.input, h.kicked) == (input, kicked) => h.ticks += 1,
            _ => held.push(Held {
                ticks: 1,
                input,
                kicked,
            }),
        }
    }

    /// Somebody left the race, the sim at `tick`.
    pub fn leave(&mut self, tick: u64, id: u32) {
        self.left.push((tick as u32, id));
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = postcard::to_allocvec(self).expect("a recording serializes");
        if !self.coded.is_empty() {
            bytes.extend(postcard::to_allocvec(&self.coded).expect("presses serialize"));
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (mut recording, rest): (Self, _) = postcard::take_from_bytes(bytes).ok()?;
        if !rest.is_empty() {
            recording.coded = postcard::from_bytes(rest).ok()?;
        }
        Some(recording)
    }

    /// The race on its grid, to be ridden again.
    pub fn replay(self) -> Replay {
        let people: Vec<u32> = self.people.iter().map(|(id, _)| *id).collect();
        let bots = Bots::Horses(self.horses.clone());
        Replay {
            ride: Ride::new(self.rules, self.seed, self.tick_rate, &people, &bots),
            at: (self.people.iter().chain(&self.coded))
                .map(|&(id, _)| (id, (0, 0)))
                .collect(),
            left: 0,
            recording: Arc::new(self),
        }
    }
}

/// A recorded race being ridden again.
#[derive(Debug, Clone)]
pub struct Replay {
    pub ride: Ride,
    recording: Arc<Recording>,
    /// Where each one's presses are read: which [`Held`], and how many of
    /// its ticks are used.
    at: BTreeMap<u32, (usize, u32)>,
    /// How many of those who left have.
    left: usize,
}

impl Replay {
    /// One tick, as it went.
    pub fn step(&mut self) -> Vec<Event> {
        let now = self.ride.sim.tick as u32;
        while let Some(&(tick, id)) = self.recording.left.get(self.left)
            && tick <= now
        {
            self.ride.retire(id);
            self.left += 1;
        }
        let (recording, at) = (&self.recording, &mut self.at);
        self.ride.step(|r| {
            let mut all = recording.people.iter().chain(&recording.coded);
            let (_, held) = all.find(|(id, _)| *id == r.id)?;
            let (k, used) = at.get_mut(&r.id)?;
            let now = held.get(*k)?;
            *used += 1;
            if *used >= now.ticks {
                (*k, *used) = (*k + 1, 0);
            }
            Some((now.input, now.kicked))
        })
    }
}

/// A saved state every so many ticks (10 s): a jump rides on from the last
/// one before it.
const SAVE_EVERY: u64 = 200;

/// A recorded race to be watched. It is ridden to its end once before it is
/// shown ([`Playback::ready`]), to see that it ends as the real one did
/// ([`Playback::result`]) and to have states to jump from.
pub struct Playback {
    /// The race as it is watched.
    pub now: Replay,
    /// The first ride through, until it is over.
    ahead: Replay,
    saved: Vec<Replay>,
}

impl Playback {
    pub fn new(recording: Recording) -> Self {
        let now = recording.replay();
        Self {
            ahead: now.clone(),
            saved: vec![now.clone()],
            now,
        }
    }

    /// Rides up to `ticks` further ahead; `true` once the race is over there.
    pub fn ready(&mut self, ticks: u32) -> bool {
        for _ in 0..ticks {
            if self.ahead.ride.race.over() {
                break;
            }
            self.ahead.step();
            if self.ahead.ride.sim.tick.is_multiple_of(SAVE_EVERY) {
                self.saved.push(self.ahead.clone());
            }
        }
        self.ahead.ride.race.over()
    }

    /// How the race ended (once it is `ready`).
    pub fn result(&self) -> RaceView {
        self.ahead.ride.race.view()
    }

    /// The next tick; once the race is over it stands still.
    pub fn step(&mut self) -> Vec<Event> {
        if self.now.ride.race.over() {
            return Vec::new();
        }
        self.now.step()
    }

    /// Seconds from GO to where it is, and to where it was over.
    pub fn time(&self) -> f64 {
        self.seconds(self.now.ride.sim.tick)
    }

    pub fn length(&self) -> f64 {
        self.seconds(self.ahead.ride.sim.tick)
    }

    fn seconds(&self, tick: u64) -> f64 {
        let rate = self.now.recording.tick_rate;
        (tick as f64 - countdown_ticks(rate) as f64) / rate.max(1) as f64
    }

    /// Jumps to `seconds` after GO (before it: on the grid), as far as the
    /// race is ridden through.
    pub fn jump(&mut self, seconds: f64) {
        let rate = self.now.recording.tick_rate;
        let tick = (seconds * rate as f64).round() + countdown_ticks(rate) as f64;
        let tick = (tick.max(0.0) as u64).min(self.ahead.ride.sim.tick);
        let before = self.saved.iter().rfind(|r| r.ride.sim.tick <= tick);
        self.now = before.unwrap_or(&self.saved[0]).clone();
        while self.now.ride.sim.tick < tick {
            self.now.step();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::horses::Strategy;

    #[test]
    fn a_playback_knows_the_end_first_and_jumps_there_and_back() {
        let horse = |k: usize| Horse {
            number: k as u32 + 1,
            name: format!("Horse {k}"),
            strategy: Strategy::ALL[k],
            settings: BTreeMap::new(),
        };
        let horses = (0..6).map(horse).collect();
        let mut recording = Recording::new(RaceRules::new(1, 3), 5, 20, &[9], horses);
        for tick in 0..900 {
            let brake = if tick == 700 { Input::BRAKE } else { 0 };
            recording.press(
                9,
                (
                    Input {
                        steer: 5,
                        buttons: brake,
                    },
                    None,
                ),
            );
        }
        recording.leave(900, 9);
        // Ridden from start to end, each tick's riders.
        let mut straight = recording.clone().replay();
        let mut went = vec![format!("{:?}", straight.ride.sim.riders)];
        while !straight.ride.race.over() {
            straight.step();
            went.push(format!("{:?}", straight.ride.sim.riders));
        }
        let mut p = Playback::new(recording);
        assert_eq!(p.time(), -5.0, "on the grid");
        while !p.ready(150) {}
        assert_eq!(p.result(), straight.ride.race.view());
        assert!((p.length() - ((went.len() - 1) as f64 / 20.0 - 5.0)).abs() < 1e-9);
        assert_eq!(p.now.ride.sim.tick, 0, "still to be watched");
        // Forth, back, over the leaving, onto a saved state, past both ends.
        for t in [60.0, 12.35, 39.9, 40.1, 5.0, -5.0, -99.0, 1e9] {
            p.jump(t);
            let tick = ((t * 20.0) as i64 + 100).clamp(0, went.len() as i64 - 1) as usize;
            assert_eq!(p.now.ride.sim.tick, tick as u64, "{t}");
            assert_eq!(format!("{:?}", p.now.ride.sim.riders), went[tick], "{t}");
        }
        // And it rides on from there as it went.
        p.jump(50.0);
        for state in &went[1101..1200] {
            p.step();
            assert_eq!(&format!("{:?}", p.now.ride.sim.riders), state);
        }
    }

    #[test]
    fn presses_are_kept_in_runs_and_read_back_tick_by_tick() {
        let rules = RaceRules::new(1, 3);
        let mut r = Recording::new(rules, 3, 20, &[4], Vec::new());
        let press = |steer, buttons| Input { steer, buttons };
        let mut all = vec![(press(0, 0), None); 500];
        all.extend([(press(127, Input::KICK), Some(9)), (press(127, 0), None)]);
        for &p in &all {
            r.press(4, p);
        }
        r.press(5, all[0]); // nobody we know
        assert_eq!(r.people[0].1.len(), 3);
        assert!(r.to_bytes().len() < 40, "{}", r.to_bytes().len());
        assert_eq!(Recording::from_bytes(&r.to_bytes()), Some(r.clone()));
        assert_eq!(Recording::from_bytes(&r.to_bytes()[..10]), None);
        let mut replay = r.replay();
        for k in 0..all.len() {
            assert_eq!(replay.ride.sim.tick, k as u64);
            replay.step();
        }
        assert_eq!(replay.at[&4], (3, 0), "all used up");
        replay.step(); // and it rides straight on
    }
}
