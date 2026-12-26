//! Odd situations: views no drill makes, to see whether the code crashes,
//! answers nonsense, takes too long or answers the same view differently.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use gallop_horse_api::*;
use gallop_shared::rng::Rng;
use gallop_shared::world::ROAD_EDGE;

use crate::{Check, Failure};

pub const NAME: &str = "odd-situations";
const VIEWS: usize = 4000;
/// The longest an answer may take, seconds: a tick is 0.05 for everybody.
const LONGEST_S: f64 = 0.001;

pub fn check(code: Code, seed: u32) -> Check {
    let mut rng = Rng::new(seed as u64 ^ 0x0DD5_17E5);
    let mut memory: Memory = [0.0; 64];
    let mut failures = Vec::new();
    for track in 0..VIEWS {
        // A new race now and then.
        if track % 200 == 0 {
            memory = [0.0; 64];
        }
        let view = view(&mut rng, track);
        if let Err(what) = answer(code, &view, &mut memory) {
            failures.push(Failure {
                track,
                at: None,
                what,
            });
            memory = [0.0; 64];
        }
    }
    let about = "on views with nothing, everything or extremes in them: no crash, steering is a number, \
                 the same view gets the same answer, within 1 ms";
    Check::new(NAME, about, (VIEWS, VIEWS), failures)
}

fn answer(code: Code, view: &View, memory: &mut Memory) -> Result<(), String> {
    let before = *memory;
    let ask = |memory: &mut Memory| {
        let start = Instant::now();
        let answer = catch_unwind(AssertUnwindSafe(|| code(view, memory)));
        (answer, start.elapsed().as_secs_f64())
    };
    let (first, mut took) = ask(memory);
    let first = first.map_err(|panic| {
        let why = panic.downcast_ref::<String>().cloned();
        let why = why.or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
        format!(
            "it crashed: {} ({})",
            why.unwrap_or_default(),
            describe(view)
        )
    })?;
    if !first.steer.is_finite() {
        return Err(format!("steer is {} ({})", first.steer, describe(view)));
    }
    let mut again = before;
    let (second, second_took) = ask(&mut again);
    let same = second.is_ok_and(|s| s == first)
        && again
            .iter()
            .zip(memory.iter())
            .all(|(a, b)| a.to_bits() == b.to_bits());
    if !same {
        return Err(format!("two answers to the same view ({})", describe(view)));
    }
    // The computer may have been busy: the quickest of a few counts.
    took = took.min(second_took);
    for _ in 0..5 {
        if took <= LONGEST_S {
            return Ok(());
        }
        took = took.min(ask(&mut before.clone()).1);
    }
    if took <= LONGEST_S {
        return Ok(());
    }
    Err(format!(
        "it took {:.1} ms ({})",
        took * 1000.0,
        describe(view)
    ))
}

fn describe(v: &View) -> String {
    format!(
        "speed {:.1}, x {:.1}, on foot {}, {} riders, {} hazards, {} things, {} orbs",
        v.me.speed,
        v.me.x,
        v.me.on_foot,
        v.riders.len(),
        v.hazards.len(),
        v.road.things.len(),
        v.orbs.len()
    )
}

/// A list with nothing in it, as much as fits, or something in between.
fn some<T: Copy + Default, const N: usize>(
    rng: &mut Rng,
    mut one: impl FnMut(&mut Rng) -> T,
) -> List<T, N> {
    let count = match rng.range_usize(0, 3) {
        0 => 0,
        1 => N,
        _ => rng.range_usize(1, 3),
    };
    (0..count).map(|_| one(rng)).collect()
}

/// One of the ends, 0, or anything between.
fn value(rng: &mut Rng, lo: f32, hi: f32) -> f32 {
    match rng.range_usize(0, 5) {
        0 => lo,
        1 => hi,
        2 => 0.0_f32.clamp(lo, hi),
        _ => rng.range(lo, hi),
    }
}

fn view(rng: &mut Rng, track: usize) -> View {
    let coin = |rng: &mut Rng| rng.chance(0.5);
    // `start..end` ahead and `left..right` across.
    let place = |rng: &mut Rng| {
        let (start, left) = (value(rng, -20.0, SIGHT), value(rng, -9.4, 9.4));
        let (long, wide) = (value(rng, 0.0, 40.0), value(rng, 0.0, 19.0));
        (start, start + long, left, left + wide)
    };
    let hazard_kind = |rng: &mut Rng| {
        [
            HazardKind::Tree,
            HazardKind::Boulder,
            HazardKind::Cattle,
            HazardKind::Vine,
            HazardKind::Lasso,
        ][rng.range_usize(0, 4)]
    };
    let on_foot = rng.chance(0.1);
    let x = value(rng, -15.0, 15.0);
    let me = Me {
        x,
        speed: value(rng, 0.0, 60.0),
        side_speed: value(rng, -7.0, 7.0),
        settles_at: x + value(rng, -1.0, 1.0),
        on_foot,
        airborne: !on_foot && rng.chance(0.2),
        flying: !on_foot && rng.chance(0.1),
        can_kick: coin(rng),
        can_jump: coin(rng),
        brake: value(rng, 0.0, 1.0),
        since_brake: value(rng, 0.0, BRAKE_HOLD),
        held: [
            None,
            Some(Spell::Shield),
            Some(Spell::Thunder),
            Some(Spell::Wind),
            Some(Spell::Vine),
            Some(Spell::Lasso),
        ][rng.range_usize(0, 5)],
        shield: value(rng, 0.0, 6.0),
        wind: value(rng, 0.0, 3.0),
        stumble: value(rng, 0.0, 1.0),
        boost: value(rng, 0.0, 2.5),
        slingshot: value(rng, 0.0, 1.5),
        thunder: coin(rng),
        wake: value(rng, 0.0, 1.0),
        tow: value(rng, 0.0, 1.0),
    };
    let straight = coin(rng);
    let road = Road {
        bends: [(); BENDS].map(|()| {
            if straight {
                0.0
            } else {
                value(rng, -0.0125, 0.0125)
            }
        }),
        bends_from: value(rng, -5.0, 0.0),
        rain: some(rng, |rng| {
            let (start, end, ..) = place(rng);
            Stretch { start, end }
        }),
        things: some(rng, |rng| {
            let (start, end, left, right) = place(rng);
            let kinds = [
                ThingKind::Rock,
                ThingKind::Mud,
                ThingKind::Pad,
                ThingKind::Ramp,
            ];
            Thing {
                kind: kinds[rng.range_usize(0, 3)],
                start,
                end,
                left,
                right,
            }
        }),
        cliffs: some(rng, |rng| Cliff {
            ahead: value(rng, 0.0, SIGHT),
            drop: value(rng, 4.0, 10.0),
        }),
        bridges: some(rng, |rng| {
            let (start, _, left, _) = place(rng);
            Bridge {
                start,
                end: start + value(rng, 6.0, 9.0),
                beam_left: left,
                beam_right: left + 1.4,
            }
        }),
        sites: some(rng, |rng| Site {
            kind: hazard_kind(rng),
            ahead: value(rng, 0.0, SIGHT),
            side: if coin(rng) { -1.0 } else { 1.0 },
        }),
    };
    let mut riders: List<Other, 16> = some(rng, |rng| Other {
        who: rng.range_usize(0, 11) as u32,
        ahead: value(rng, -SIGHT, SIGHT),
        x: value(rng, -15.0, 15.0),
        speed: value(rng, 0.0, 60.0),
        side_speed: value(rng, -7.0, 7.0),
        on_foot: rng.chance(0.2),
        airborne: rng.chance(0.2),
        stumbling: rng.chance(0.2),
        shield: rng.chance(0.2),
        thunder: rng.chance(0.2),
    });
    riders.sort_unstable_by(|a, b| a.ahead.total_cmp(&b.ahead));
    let last = coin(rng);
    View {
        dt: 0.05,
        dice: [(); 4].map(|()| rng.next_f32()),
        me,
        road,
        riders,
        hazards: some(rng, |rng| {
            let (start, end, left, right) = place(rng);
            Hazard {
                kind: hazard_kind(rng),
                start,
                end,
                left: left.max(-ROAD_EDGE - 1.5),
                right,
                speed: value(rng, -10.0, 90.0),
                lands_in: value(rng, 0.0, 1.4),
                mine: rng.chance(0.2),
            }
        }),
        orbs: some(rng, |rng| Orb {
            ahead: value(rng, 0.0, SIGHT),
            x: value(rng, -4.5, 4.5),
        }),
        race: Race {
            time: track as f32 * 0.05,
            lap: 1 + rng.range_usize(0, 3) as u32,
            laps: 4,
            to_go: value(rng, 0.0, 12_000.0),
            done: value(rng, 0.0, 1.0),
            place: if last { 12 } else { 1 },
            riders: 12,
            gap_ahead: last.then(|| value(rng, 0.0, 5000.0)),
            gap_behind: (!last).then(|| value(rng, 0.0, 5000.0)),
        },
    }
}
