//! The golden replay: a fixed-seed game with bots, five simulated minutes,
//! fingerprinted every tick (every rider's full state, every entity, every
//! event, the taken orbs). Its hash is pinned below, so a refactor that
//! changes gameplay by even one bit fails here.
//!
//! **When a change to gameplay is intended** (tuning, a new rule, a bot
//! change), this test fails as expected: check that the other tests say the
//! new behaviour is right, then run
//! `cargo test -p gallop-shared golden -- --nocapture`, copy the printed
//! hash into [`GOLDEN`] and mention it in the commit. Never update it as
//! part of a refactor.
//!
//! A short race of bots (M19) is pinned the same way ([`GOLDEN_RACE`]).

use std::collections::BTreeMap;

use crate::bot::Bot;
use crate::race::{Race, RaceRules};
use crate::rider::Input;
use crate::sim::{Event, Sim};
use crate::world::World;

/// The pinned fingerprint of [`replay`].
const GOLDEN: u64 = 0x133a_9b7d_5886_a65d;

const SEED: u64 = 7;
const RIDERS: usize = 12;
const TICK_RATE: u32 = 20;
const SECONDS: usize = 300;

/// FNV-1a, 64 bit: simple and stable across platforms and Rust versions.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn value<T: serde::Serialize>(&mut self, value: &T) {
        let bytes = postcard::to_allocvec(value).expect("game state serializes");
        self.bytes(&(bytes.len() as u64).to_le_bytes());
        self.bytes(&bytes);
    }
}

/// Plays the game and returns its fingerprint and every event.
fn replay() -> (u64, Vec<Event>) {
    let mut sim = Sim::new(World::generate(SEED), SEED, TICK_RATE);
    // Two by spawn point, the rest placed along the start.
    sim.spawn_rider();
    sim.spawn_rider();
    for k in 2..RIDERS {
        sim.add_rider_at(10.0 + k as f64 * 5.0, (k as f32 % 5.0) - 2.0);
    }
    let mut bots: Vec<Bot> = (0..RIDERS as u64)
        .map(|k| Bot::new(SEED * 100 + k))
        .collect();
    let mut hash = Fnv::new();
    let mut all = Vec::new();
    for tick in 0..SECONDS * TICK_RATE as usize {
        let inputs: Vec<Input> = bots
            .iter_mut()
            .enumerate()
            .map(|(i, b)| b.think(&sim, i))
            .collect();
        // Kickers claim the rider their kick would hit, as the server
        // hears from players (`step_claimed`).
        let claims: Vec<Option<u32>> = (0..sim.riders.len())
            .map(|i| {
                if !inputs[i].pressed(Input::KICK) {
                    return None;
                }
                let side = sim.kick_aim(i, inputs[i].steer());
                let j = sim.kick_target(i, side, sim.riders[i].thunder)?;
                Some(sim.riders[j].id)
            })
            .collect();
        let events = sim.step_claimed(&inputs, &claims);
        // Offline play summons riders back toward the player every tick.
        if tick % TICK_RATE as usize == 0 {
            sim.summon_back(0);
        }
        hash.value(&sim.tick);
        hash.value(&sim.riders);
        hash.value(&sim.entities);
        hash.value(&events);
        hash.value(&sim.taken_orbs().collect::<Vec<_>>());
        all.extend(events);
    }
    (hash.0, all)
}

#[test]
fn golden_replay_is_unchanged() {
    let (hash, events) = replay();
    println!("golden replay hash: {hash:#018x}");
    // The replay must exercise the game, or the hash guards little.
    let count = |f: fn(&Event) -> bool| events.iter().filter(|e| f(e)).count();
    let seen = [
        ("unseats", count(|e| matches!(e, Event::Unseat { .. }))),
        (
            "spells cast",
            count(|e| matches!(e, Event::SpellCast { .. })),
        ),
        (
            "spells picked",
            count(|e| matches!(e, Event::SpellPicked { .. })),
        ),
        ("launches", count(|e| matches!(e, Event::Launched { .. }))),
        ("speed pads", count(|e| matches!(e, Event::SpeedPad { .. }))),
        ("respawns", count(|e| matches!(e, Event::Respawned { .. }))),
        ("jumps", count(|e| matches!(e, Event::JumpStarted { .. }))),
        ("kicks", count(|e| matches!(e, Event::KickStarted { .. }))),
    ];
    println!("{seen:?}");
    for (what, n) in seen {
        assert!(n > 0, "the replay has no {what}");
    }
    assert_eq!(
        hash, GOLDEN,
        "gameplay changed: the golden replay hash is {hash:#018x} (see the module docs)"
    );
}

/// The pinned fingerprint of [`race_replay`].
const GOLDEN_RACE: u64 = 0x3bc4_fa84_3c6a_c87a;

/// Two laps of 3 km by 12 bots, from the grid until half a minute after
/// the last one finished; returns its fingerprint and how many finished.
fn race_replay() -> (u64, usize) {
    let rules = RaceRules::new(2, 3);
    let (mut race, mut sim) = Race::new(rules, SEED, TICK_RATE, &[], RIDERS);
    let mut bots: BTreeMap<u32, Bot> = sim
        .riders
        .iter()
        .map(|r| (r.id, Bot::new(SEED * 100 + r.id as u64)))
        .collect();
    let mut hash = Fnv::new();
    let mut after = 0;
    while after < 30 * TICK_RATE {
        let inputs: Vec<Input> = (0..sim.riders.len())
            .map(|i| bots.get_mut(&sim.riders[i].id).unwrap().think(&sim, i))
            .collect();
        let events = race.step(&mut sim, &inputs, &[]);
        hash.value(&sim.tick);
        hash.value(&sim.riders);
        hash.value(&sim.entities);
        hash.value(&events);
        // The table as it was when the hash was pinned, field by field.
        let v = race.view();
        let lines: Vec<_> = v
            .lines
            .iter()
            .map(|l| (l.id, l.bot, l.s, l.laps, l.finish, l.best_lap, l.unseats))
            .collect();
        hash.value(&(v.rules, v.countdown, v.time, v.ends_in, v.over, lines));
        after += race.over() as u32;
        assert!(sim.tick < 900 * TICK_RATE as u64, "the race never ends");
    }
    let lines = race.view().lines;
    let finished = lines.iter().filter(|l| l.finish.is_some()).count();
    (hash.0, finished)
}

#[test]
fn golden_race_is_unchanged() {
    let (hash, finished) = race_replay();
    println!("golden race hash: {hash:#018x}");
    assert_eq!(finished, RIDERS);
    assert_eq!(
        hash, GOLDEN_RACE,
        "races changed: the golden race hash is {hash:#018x} (see the module docs)"
    );
}

#[test]
fn the_replay_is_deterministic() {
    assert_eq!(replay().0, replay().0);
}
