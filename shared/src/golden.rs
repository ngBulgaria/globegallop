//! The golden replay: a fixed-seed game with bots, five simulated minutes,
//! fingerprinted every tick (every rider's full state, every entity, every
//! event, the taken orbs). Its hash is pinned below, so a refactor that
//! changes gameplay by even one bit fails here.
//!
//! **When a change to gameplay is intended** (tuning, a new rule, a bot
//! change), this test fails as expected: check that the other tests say the
//! new behaviour is right, then run
//! `UPDATE_GOLDEN=1 cargo test -p gallop-shared golden -- --nocapture`, copy
//! the printed hash into [`GOLDEN`] and mention it in the commit. Never update
//! it as part of a refactor.
//!
//! A short race of bots (M19) is pinned the same way ([`GOLDEN_RACE`]), and so
//! is a featured race with people in it, written down, packed and ridden again
//! ([`GOLDEN_FEATURED`], M36). Its recording and how it ended are also in
//! `tests/client/featured.rec` and `.json` (written with `UPDATE_GOLDEN`): the
//! client's tests ride it again as WebAssembly. Together they are the version of how the game
//! rides ([`RIDING`]): a recording made under another one is not shown.

/// The pinned fingerprint of `replay`.
const GOLDEN: u64 = 0x4793_aefc_aaa1_de34;
/// The pinned fingerprint of `race_replay`.
const GOLDEN_RACE: u64 = 0xf4b9_2c92_eed1_7064;
/// The pinned fingerprint of `featured_race`.
const GOLDEN_FEATURED: u64 = 0x561c_abf3_d89a_423c;

/// How this game rides: any change to it changes this number.
pub const RIDING: u64 = GOLDEN ^ GOLDEN_RACE.rotate_left(21) ^ GOLDEN_FEATURED.rotate_left(42);

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::bot::Bot;
    use crate::horses::{Horse, SETTINGS, Strategy};
    use crate::race::{Race, RaceRules, RaceView};
    use crate::recording::Recording;
    use crate::ride::{Bots, Pressed, Ride};
    use crate::rider::Input;
    use crate::sim::{Event, Sim};
    use crate::world::World;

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

    /// The horses of [`featured_race`]: two of every strategy, one with its
    /// settings all the way down and one all the way up (made up here, so the
    /// stable's horses can change without changing the game).
    fn horses() -> Vec<Horse> {
        let horse = |k: usize| Horse {
            number: k as u32 + 1,
            name: format!("Horse {}", k + 1),
            strategy: Strategy::ALL[k / 2],
            settings: SETTINGS
                .iter()
                .filter(|s| s.strategy == Strategy::ALL[k / 2])
                .map(|s| {
                    (
                        s.key.to_string(),
                        if k.is_multiple_of(2) { s.min } else { s.max },
                    )
                })
                .collect(),
        };
        (0..RIDERS).map(horse).collect()
    }

    /// A tick of a race: everyone's full state, the table and what happened.
    fn fingerprint(hash: &mut Fnv, ride: &Ride, events: &[Event]) {
        hash.value(&ride.sim.tick);
        hash.value(&ride.sim.riders);
        hash.value(&ride.sim.entities);
        hash.value(&events);
        hash.value(&ride.race.view());
    }

    /// Two laps of 3 km by three people and nine horses. The people ride like
    /// bots and kick whoever is in reach; one leaves on the way. Returns the race
    /// written down and packed, its fingerprint, what happened and how it ended.
    fn featured_race() -> (Vec<u8>, u64, Vec<Event>, RaceView) {
        let people = [21, 7, 9];
        let rules = RaceRules::new(2, 3);
        let horses = horses()[..RIDERS - people.len()].to_vec();
        let (seed, bots) = (SEED as u32, Bots::Horses(horses.clone()));
        let mut ride = Ride::new(rules, seed, TICK_RATE, &people, &bots);
        let mut recording = Recording::new(rules, seed, TICK_RATE, &people, horses);
        let mut players: BTreeMap<u32, Bot> = people
            .iter()
            .map(|&id| (id, Bot::new(SEED * 100 + id as u64)))
            .collect();
        let (mut hash, mut all) = (Fnv::new(), Vec::new());
        while !ride.race.over() {
            let sim = &ride.sim;
            if sim.tick == 90 * TICK_RATE as u64 {
                recording.leave(sim.tick, 7);
                players.remove(&7);
                ride.retire(7);
            }
            let sim = &ride.sim;
            let pressed: BTreeMap<u32, Pressed> = (sim.riders.iter().enumerate())
                .filter_map(|(i, r)| {
                    let mut input = players.get_mut(&r.id)?.think(sim, i);
                    let kicked = sim.kick_target(i, sim.kick_aim(i, input.steer()), r.thunder);
                    input.buttons |= kicked.map_or(0, |_| Input::KICK);
                    Some((r.id, (input, kicked.map(|j| sim.riders[j].id))))
                })
                .collect();
            for (&id, &p) in &pressed {
                recording.press(id, p);
            }
            let events = ride.step(|r| pressed.get(&r.id).copied());
            fingerprint(&mut hash, &ride, &events);
            all.extend(events);
        }
        (recording.to_bytes(), hash.0, all, ride.race.view())
    }

    #[test]
    fn golden_featured_race_is_unchanged_and_rides_again_the_same() {
        let (bytes, hash, events, end) = featured_race();
        let kicked_off = (events.iter())
            .filter(|e| matches!(e, Event::Unseat { by: 21 | 7 | 9, .. }))
            .count();
        assert!(kicked_off > 0, "the people in it kick nobody off");
        let mut again = Recording::from_bytes(&bytes).unwrap().replay();
        let mut replayed = Fnv::new();
        while !again.ride.race.over() {
            let events = again.step();
            fingerprint(&mut replayed, &again.ride, &events);
        }
        assert_eq!(replayed.0, hash, "ridden again, the race went otherwise");
        // The packed form counts too: another one can't be read as this one.
        let mut both = Fnv(hash);
        both.bytes(&bytes);
        println!(
            "golden featured race hash: {:#018x}, {} bytes",
            both.0,
            bytes.len()
        );
        assert_eq!(
            both.0, GOLDEN_FEATURED,
            "featured races or their recordings changed: the hash is {:#018x} (see the module docs)",
            both.0
        );
        // For the client's test, in the shape of the server's `/featured/replay`.
        let ids: Vec<u32> = end.lines.iter().map(|l| l.id).collect();
        let lines: Vec<String> = (end.lines.iter())
            .map(|l| l.finish.map_or("null".to_string(), |t| t.to_string()))
            .map(|t| format!("{{ \"finish\": {t} }}"))
            .collect();
        let end = format!(
            "{{ \"ids\": {ids:?},\n  \"lines\": [{}] }}\n",
            lines.join(", ")
        );
        let file = |kind| {
            format!(
                "{}/../tests/client/featured.{kind}",
                env!("CARGO_MANIFEST_DIR")
            )
        };
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(file("rec"), &bytes).unwrap();
            std::fs::write(file("json"), &end).unwrap();
        }
        let kept = std::fs::read(file("rec")).unwrap_or_default();
        assert!(kept == bytes, "tests/client/featured.rec is another race's");
        assert_eq!(std::fs::read_to_string(file("json")).unwrap(), end);
    }

    #[test]
    fn the_replay_is_deterministic() {
        assert_eq!(replay().0, replay().0);
    }
}
