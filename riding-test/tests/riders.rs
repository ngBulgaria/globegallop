//! Tests the test: good riders pass, riders bad at one thing fail there and
//! nowhere else.

use std::path::Path;

use gallop_horse_api::*;
use gallop_horse_code::EXAMPLE;
use gallop_riding_test::{Report, Subject, drills, names, odd, races, stable, test};
use gallop_shared::horses::{Horse, Strategy};

const SEED: u32 = 7;

fn horses() -> Vec<Horse> {
    stable(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../horses")).unwrap()
}

fn ridden(horse: &Horse, code: Option<Code>, only: &[&str]) -> Report {
    let only: Vec<String> = only.iter().map(|s| s.to_string()).collect();
    let horse = horse.clone();
    test(&Subject { horse, code }, &horses(), SEED, &only)
}

fn drill_names() -> Vec<&'static str> {
    drills::ALL.iter().map(|d| d.name).collect()
}

/// The checks this code fails, the races aside.
fn failed(code: Code) -> Vec<&'static str> {
    let mut only = drill_names();
    only.push(odd::NAME);
    let report = ridden(&horses()[0], Some(code), &only);
    let failed = report.checks.iter().filter(|c| !c.passed);
    failed.map(|c| c.name).collect()
}

/// A view with only what passes these.
fn seen(v: &View, thing: fn(&Thing) -> bool, hazard: fn(HazardKind) -> bool) -> View {
    let mut v = v.clone();
    v.road.things = v.road.things.iter().filter(|t| thing(t)).copied().collect();
    v.road.sites = v
        .road
        .sites
        .iter()
        .filter(|s| hazard(s.kind))
        .copied()
        .collect();
    v.hazards = v
        .hazards
        .iter()
        .filter(|h| hazard(h.kind))
        .copied()
        .collect();
    v
}

#[test]
fn every_strategy_passes_every_drill() {
    let stable = horses();
    let mut tried: Vec<Strategy> = Vec::new();
    for horse in &stable {
        if tried.contains(&horse.strategy) {
            continue;
        }
        tried.push(horse.strategy);
        let report = ridden(horse, None, &drill_names());
        assert!(report.passed, "{}", report.text());
    }
    assert_eq!(tried.len(), 6);
}

#[test]
fn the_example_passes_everything_and_the_same_seed_is_the_same_test() {
    let all = names();
    let report = ridden(&horses()[0], Some(EXAMPLE), &all);
    assert!(report.passed, "{}", report.text());
    assert_eq!(report.checks.len(), all.len());
    let few = ["boulders", "cattle", "odd-situations"];
    let again = ridden(&horses()[0], Some(EXAMPLE), &few);
    for c in &again.checks {
        assert!(report.checks.contains(c), "{} differs alone", c.name);
    }
}

/// Bad at one thing each: its code, and the checks it must fail.
const BAD: &[(&str, Code, &[&str])] = &[
    (
        "doesn't see rocks",
        |v, m| EXAMPLE(&seen(v, |t| t.kind != ThingKind::Rock, |_| true), m),
        &["rocks"],
    ),
    (
        "doesn't see mud",
        |v, m| EXAMPLE(&seen(v, |t| t.kind != ThingKind::Mud, |_| true), m),
        &["mud"],
    ),
    (
        "doesn't see speed pads",
        |v, m| EXAMPLE(&seen(v, |t| t.kind != ThingKind::Pad, |_| true), m),
        &["speed-pads"],
    ),
    (
        "doesn't see trees",
        |v, m| EXAMPLE(&seen(v, |_| true, |h| h != HazardKind::Tree), m),
        &["falling-trees"],
    ),
    (
        "doesn't see boulders",
        |v, m| EXAMPLE(&seen(v, |_| true, |h| h != HazardKind::Boulder), m),
        &["boulders"],
    ),
    (
        "doesn't see cattle",
        |v, m| EXAMPLE(&seen(v, |_| true, |h| h != HazardKind::Cattle), m),
        &["cattle"],
    ),
    (
        "doesn't see bridges",
        |v, m| {
            let mut v = v.clone();
            v.road.bridges = List::new();
            EXAMPLE(&v, m)
        },
        &["broken-bridges"],
    ),
    (
        "doesn't see orbs",
        |v, m| {
            let mut v = v.clone();
            v.orbs = List::new();
            EXAMPLE(&v, m)
        },
        &["orbs"],
    ),
    (
        "doesn't see bends",
        |v, m| {
            let mut v = v.clone();
            v.road.bends = [0.0; BENDS];
            EXAMPLE(&v, m)
        },
        &["bends-in-rain"],
    ),
    (
        "doesn't steer in bends",
        |v, m| {
            let answer = EXAMPLE(v, m);
            let steer = if v.road.bend_at(0.0).abs() > 0.004 {
                0.0
            } else {
                answer.steer
            };
            Answer { steer, ..answer }
        },
        &["bends", "bends-in-rain"],
    ),
    (
        "steers in the air",
        |v, m| {
            let answer = EXAMPLE(v, m);
            let steer = if v.me.flying { 1.0 } else { answer.steer };
            Answer { steer, ..answer }
        },
        &["cliffs", "ramps"],
    ),
    (
        "trots up to cliffs",
        |v, m| {
            let near = v.road.cliffs.iter().any(|c| c.ahead < 60.0);
            let answer = EXAMPLE(v, m);
            Answer {
                brake: answer.brake || near && v.brake_for(6.0, 0.0),
                ..answer
            }
        },
        &["cliffs"],
    ),
    (
        "waits behind horses",
        |v, m| {
            let ahead = v
                .riders
                .iter()
                .find(|o| o.riding() && o.ahead > 0.0 && o.ahead < 12.0);
            let answer = EXAMPLE(v, m);
            let steer = ahead.map_or(answer.steer, |o| (o.x - v.me.settles_at) * 0.45);
            Answer { steer, ..answer }
        },
        &["slower-horse", "standing-horse", "slipstream"],
    ),
    (
        "stops for riders on foot",
        |v, m| {
            let near = v
                .riders
                .iter()
                .any(|o| o.on_foot && o.ahead > 0.0 && o.ahead < 40.0);
            let answer = EXAMPLE(v, m);
            Answer {
                brake: answer.brake || near && v.brake_for(0.0, 0.0),
                ..answer
            }
        },
        &["rider-on-foot"],
    ),
    (
        "never casts",
        |v, m| Answer {
            cast: false,
            ..EXAMPLE(v, m)
        },
        &["spells"],
    ),
    (
        "never kicks",
        |v, m| Answer {
            kick: false,
            ..EXAMPLE(v, m)
        },
        &["kicks"],
    ),
    (
        "always kicks",
        |v, m| Answer {
            kick: v.me.can_kick,
            ..EXAMPLE(v, m)
        },
        &["kicks"],
    ),
    (
        "stands still after a fall",
        |v, m| {
            m[60] = if v.me.on_foot { 20.0 } else { m[60] - v.dt };
            let answer = EXAMPLE(v, m);
            Answer {
                brake: answer.brake || m[60] > 0.0 && v.brake_for(0.0, 0.0),
                ..answer
            }
        },
        &["after-a-fall"],
    ),
    (
        "starts slowly",
        |v, m| {
            let answer = EXAMPLE(v, m);
            let slow = v.race.time < 30.0
                && v.riders.is_empty()
                && v.road.things.is_empty()
                && v.me.speed < 12.0
                && m[61] >= 0.0;
            m[61] = if v.me.speed > 14.0 { -1.0 } else { m[61] };
            Answer {
                brake: answer.brake || slow && v.brake_for(8.0, 0.0),
                ..answer
            }
        },
        &["clear-road"],
    ),
    (
        "crashes alone on the road",
        |v, m| {
            let _nearest = if v.race.riders > 1 && v.race.time > 100.0 {
                v.riders[0].x
            } else {
                0.0
            };
            EXAMPLE(v, m)
        },
        &["odd-situations"],
    ),
    (
        "divides by the gap ahead",
        |v, m| {
            let share = v.race.gap_ahead.map_or(0.0, |gap| (0.0 * gap) / gap);
            let answer = EXAMPLE(v, m);
            Answer {
                steer: answer.steer + share,
                ..answer
            }
        },
        &["odd-situations"],
    ),
];

#[test]
fn riders_bad_at_one_thing_fail_there_and_nowhere_else() {
    let mut wrong = Vec::new();
    for &(who, code, expected) in BAD {
        let failed = failed(code);
        if failed != expected {
            wrong.push(format!("{who}: failed {failed:?}, not {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_slow_horse_and_one_whose_code_crashes_fail_the_races() {
    let slow: Code = |v, m| {
        let answer = EXAMPLE(v, m);
        let brake = answer.brake || v.brake_for(GALLOP_SPEED * 0.9, 0.0);
        Answer { brake, ..answer }
    };
    let report = ridden(&horses()[0], Some(slow), &[races::NAME]);
    assert!(
        !report.passed && report.text().contains("too slow"),
        "{}",
        report.text()
    );

    let crashes: Code = |v, m| {
        assert!(v.race.done < 0.5, "tired");
        EXAMPLE(v, m)
    };
    let report = ridden(&horses()[0], Some(crashes), &[races::NAME]);
    let text = report.text();
    assert!(
        !report.passed && text.contains("its code crashed: tired"),
        "{text}"
    );
    assert!(
        text.contains(&format!("--seed {SEED} --only races")),
        "{text}"
    );
}
