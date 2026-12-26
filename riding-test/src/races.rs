//! Whole races against the stable as it is, the last check.

use std::collections::BTreeMap;

use gallop_shared::DEFAULT_TICK_RATE;
use gallop_shared::coded::Coded;
use gallop_shared::horses::Horse;
use gallop_shared::race::RaceRules;
use gallop_shared::ride::{Bots, Ride};
use gallop_shared::rng::Rng;

use crate::{Check, Failure, Subject, side_by_side};

pub const NAME: &str = "races";
const RACES: usize = 48;
/// Its average time may be so many times the slowest other horse's.
pub const SLOWER: f64 = 1.02;
/// Laps and lap km, as the featured races have them.
const LENGTHS: [(u32, u32); 8] = [
    (1, 3),
    (2, 3),
    (3, 3),
    (4, 3),
    (1, 6),
    (2, 6),
    (1, 9),
    (1, 12),
];

/// One race: each horse's number, place and seconds a km (none: it didn't
/// finish), and why our horse's code crashed.
#[derive(Debug, Clone, PartialEq)]
struct Raced {
    lines: Vec<(u32, Option<f64>)>,
    crash: Option<String>,
}

fn race(subject: &Subject, stable: &[Horse], seed: u32, k: usize) -> Raced {
    let mut rng = Rng::new((seed as u64) << 32 | k as u64);
    let (laps, km) = LENGTHS[k % LENGTHS.len()];
    let (rules, seed) = (RaceRules::new(laps, km), rng.next_u64() as u32);
    // The grid is another one every time.
    let mut horses = stable.to_vec();
    for i in (1..horses.len()).rev() {
        horses.swap(i, rng.range_usize(0, i));
    }
    let field = Bots::Horses(horses.clone());
    let mut ride = Ride::new(rules, seed, DEFAULT_TICK_RATE, &[], &field);
    let ids: Vec<u32> = ride.sim.riders.iter().map(|r| r.id).collect();
    let numbers: BTreeMap<u32, u32> = ids
        .into_iter()
        .zip(horses.iter().map(|h| h.number))
        .collect();
    let codes = numbers.iter().filter_map(|(&id, &number)| {
        let code = if number == subject.horse.number {
            subject.code
        } else {
            gallop_horse_code::code_of(number)
        };
        Some((id, code?))
    });
    let mut coded = Coded::new(seed, &ride.sim, codes);
    let mut crash = None;
    while !ride.race.over() {
        let (answers, crashes) = coded.answers(&ride);
        for c in crashes {
            if numbers[&c.id] == subject.horse.number {
                crash = Some(c.why);
            }
        }
        ride.step(|r| Some((*answers.get(&r.id)?, None)));
    }
    let lines = ride.race.view().lines;
    let time = |t: f32| t as f64 / (laps * km) as f64;
    Raced {
        lines: (lines.iter())
            .map(|l| (numbers[&l.id], l.finish.map(time)))
            .collect(),
        crash,
    }
}

pub fn check(subject: &Subject, stable: &[Horse], seed: u32) -> Check {
    let me = subject.horse.number;
    // The first race twice: the same both times?
    let mut races = side_by_side(RACES + 1, |k| race(subject, stable, seed, k % RACES));
    let again = races.pop();
    let mut failures = Vec::new();
    let mut fail = |track, what| {
        failures.push(Failure {
            track,
            at: None,
            what,
        })
    };
    for (track, r) in races.iter().enumerate() {
        let finished = r.lines.iter().any(|&(n, time)| n == me && time.is_some());
        if let Some(why) = &r.crash {
            fail(track, format!("its code crashed: {why}"));
        } else if !finished {
            fail(track, "didn't finish".into());
        } else if track == 0 && again.as_ref() != Some(r) {
            fail(track, "the same race twice went two ways".into());
        }
    }
    let average = |number: u32| {
        let times = races.iter().flat_map(|r| &r.lines);
        let mine: Vec<f64> = times
            .filter(|l| l.0 == number)
            .filter_map(|l| l.1)
            .collect();
        mine.iter().sum::<f64>() / mine.len().max(1) as f64
    };
    let places = |place: usize| {
        (races.iter())
            .filter(|r| r.lines[..place].iter().any(|l| l.0 == me))
            .count()
    };
    let others = stable.iter().filter(|h| h.number != me);
    let slowest = others.map(|h| average(h.number)).fold(0.0, f64::max);
    let mine = average(me);
    let about = format!(
        "finishes all {RACES} races, at most {:.0}% slower than the slowest other horse on average \
         (it took {mine:.1} s a km, the slowest other {slowest:.1}; {} won, {} in the first three)",
        (SLOWER - 1.0) * 100.0,
        places(1),
        places(3),
    );
    let too_slow = mine > slowest * SLOWER;
    let mut check = Check::new(NAME, about, (RACES, RACES), failures);
    if too_slow {
        check.passed = false;
        let what =
            format!("too slow: {mine:.1} s a km, the slowest other horse takes {slowest:.1}");
        check.failures.insert(
            0,
            Failure {
                track: 0,
                at: None,
                what,
            },
        );
    }
    check
}
