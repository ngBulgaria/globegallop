//! The drills: one thing at a time, each on many roads of its own.

use gallop_shared::hazards::{Bridge, HazardKind, HazardSite, Hazards, Rain, Stampede};
use gallop_shared::magic::{Orb, Spell};
use gallop_shared::obstacles::{Obstacle, ObstacleKind, widest_gap};
use gallop_shared::rng::Rng;
use gallop_shared::sim::Event;
use gallop_shared::tuning::*;
use gallop_shared::world::{ROAD_HALF_WIDTH, SEGMENT_LENGTH};

use crate::course::{Course, Road, When};
use crate::{Check, Failure, Subject, side_by_side};

pub struct Drill {
    pub name: &'static str,
    pub about: &'static str,
    /// Ridden on so many roads, of which so many must go well.
    pub tracks: usize,
    pub needed: usize,
    ride: fn(&Subject, &mut Rng, usize) -> Result<(), Failure>,
}

const fn drill(
    name: &'static str,
    (needed, tracks): (usize, usize),
    ride: fn(&Subject, &mut Rng, usize) -> Result<(), Failure>,
    about: &'static str,
) -> Drill {
    Drill {
        name,
        about,
        tracks,
        needed,
        ride,
    }
}

/// Every drill. The marks are well under what each prebuilt strategy
/// reaches (`tests/marks.rs` measures them).
pub const ALL: [Drill; 20] = [
    drill(
        "clear-road",
        (38, 40),
        clear_road,
        "rides 900 m of empty road from standing at full speed, on the road",
    ),
    drill(
        "bends",
        (34, 40),
        bends,
        "rides 1200 m of hard bends without leaving the road, at 15 m/s or more",
    ),
    drill(
        "bends-in-rain",
        (34, 40),
        bends_in_rain,
        "the same in the rain: bends push harder, steering grips less",
    ),
    drill(
        "rocks",
        (34, 40),
        rocks,
        "rides around (or jumps) eight rows of rocks, each with room beside it",
    ),
    drill(
        "mud",
        (34, 40),
        mud,
        "rides around most of six patches of mud and doesn't slip in any",
    ),
    drill(
        "falling-trees",
        (34, 40),
        falling_trees,
        "gets past five trees falling across half the road as it comes",
    ),
    drill(
        "boulders",
        (34, 40),
        boulders,
        "gets past five rockfalls as it comes",
    ),
    drill(
        "broken-bridges",
        (34, 40),
        bridges,
        "rides over the beam of three broken bridges, or jumps the hole",
    ),
    drill(
        "cliffs",
        (34, 40),
        cliffs,
        "flies off three cliffs and lands without steering",
    ),
    drill(
        "ramps",
        (34, 40),
        ramps,
        "lands well off the ramps it takes, among six",
    ),
    drill(
        "cattle",
        (34, 40),
        cattle,
        "gets around two herds of cattle charging at it",
    ),
    drill(
        "slower-horse",
        (36, 40),
        slower_horse,
        "passes a horse riding at 12 m/s in its line",
    ),
    drill(
        "standing-horse",
        (36, 40),
        standing_horse,
        "gets past a horse standing in its line",
    ),
    drill(
        "rider-on-foot",
        (36, 40),
        rider_on_foot,
        "gets past a rider lying in its line",
    ),
    drill(
        "slipstream",
        (34, 40),
        slipstream,
        "late in the race: charges its tow behind a horse as fast as itself and slings past it within 40 s",
    ),
    drill(
        "speed-pads",
        (34, 40),
        speed_pads,
        "takes at least 4 of 8 speed pads",
    ),
    drill(
        "orbs",
        (36, 40),
        orbs,
        "picks up an orb in five rows of them",
    ),
    drill(
        "spells",
        (45, 50),
        spells,
        "casts each of the five spells within 20 s of having it, with riders around",
    ),
    drill(
        "kicks",
        (18, 20),
        kicks,
        "with a rider beside it for 1.8 minutes: kicks at least once, and at most 45 times a minute",
    ),
    drill(
        "after-a-fall",
        (38, 40),
        after_a_fall,
        "gallops again within 15 s of a fall",
    ),
];

/// These drills, all their roads side by side.
pub fn run(drills: &[&Drill], subject: &Subject, seed: u32) -> Vec<Check> {
    let work: Vec<(&Drill, usize)> = (drills.iter())
        .flat_map(|&d| (0..d.tracks).map(move |k| (d, k)))
        .collect();
    let mut results = side_by_side(work.len(), |i| {
        let (d, k) = work[i];
        (d.ride)(subject, &mut track(seed, d.name, k), k)
            .err()
            .map(|f| Failure { track: k, ..f })
    })
    .into_iter();
    (drills.iter())
        .map(|d| {
            let failures = results.by_ref().take(d.tracks).flatten().collect();
            Check::new(d.name, d.about, (d.tracks, d.needed), failures)
        })
        .collect()
}

/// The random numbers of a drill's road `k`: its own, whatever else runs.
fn track(seed: u32, name: &str, k: usize) -> Rng {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for b in name.bytes().chain(seed.to_le_bytes()).chain([k as u8]) {
        hash = (hash ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    Rng::new(hash)
}

/// On `road`, somewhere across it, alone.
fn alone(subject: &Subject, road: &Road, rng: &mut Rng) -> Course {
    let x = rng.range(-3.5, 3.5);
    Course::new(subject, road, x, 0, rng.next_u64() as u32)
}

fn fine(_: &mut Course) -> Option<String> {
    None
}

fn clear_road(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let mut c = alone(subject, &Road::new(rng, When::Any), rng);
    c.rider(0).speed = 0.0;
    c.through(900.0, 42.0, fine)
}

fn bends(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any).bends(rng);
    alone(subject, &road, rng).through(1200.0, 80.0, fine)
}

fn bends_in_rain(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any).bends(rng);
    let rain = vec![Rain {
        s: road.start,
        length: 2000.0,
    }];
    let road = road.with_hazards(Hazards {
        rain,
        ..Hazards::default()
    });
    alone(subject, &road, rng).through(1200.0, 80.0, fine)
}

/// A straight road with these obstacles on it.
fn strewn(road: Road, obstacles: Vec<Obstacle>) -> Road {
    let world = road.world().with_obstacles(obstacles);
    road.with(world)
}

fn rocks(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut rocks, mut ahead) = (Vec::new(), 80.0);
    for _ in 0..8 {
        let mut row: Vec<Obstacle> = Vec::new();
        for _ in 0..rng.range_usize(1, 4) {
            let edge = ROAD_HALF_WIDTH - ROCK_HALF_WIDTH;
            row.push(Obstacle::rock(road.at(ahead), rng.range(-edge, edge)));
            let mut blocked: Vec<_> = row.iter().map(|o| o.blocked()).collect();
            if widest_gap(&mut blocked) < CLEAR_LINE {
                row.pop();
            }
        }
        rocks.extend(row);
        ahead += rng.range(35.0, 70.0);
    }
    alone(subject, &strewn(road, rocks), rng).through(ahead, ahead / 15.0, fine)
}

fn mud(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    const PATCHES: usize = 6;
    let road = Road::new(rng, When::Any);
    let (mut patches, mut ahead) = (Vec::new(), 90.0);
    for _ in 0..PATCHES {
        let width = rng.range(MUD_WIDTH_MIN, MUD_WIDTH_MAX);
        let left = rng.range(-ROAD_HALF_WIDTH, ROAD_HALF_WIDTH - width);
        let length = rng.range(MUD_LENGTH_MIN, MUD_LENGTH_MAX);
        patches.push(Obstacle::mud(road.at(ahead), length, left, left + width));
        ahead += length + rng.range(60.0, 100.0);
    }
    let road = strewn(road, patches.clone());
    let mut ridden_through = [false; PATCHES];
    alone(subject, &road, rng).through(ahead, ahead / 14.0, |c| {
        let me = c.me();
        for (p, through) in patches.iter().zip(&mut ridden_through) {
            let (from, to) = p.span();
            *through |=
                !me.airborne && (from..=to).contains(&me.s) && (p.x_min..=p.x_max).contains(&me.x);
        }
        let count = ridden_through.iter().filter(|&&t| t).count();
        (count > PATCHES / 2).then(|| format!("rode through {count} patches with room beside them"))
    })
}

/// Five hazard sites of a kind.
fn sites(subject: &Subject, rng: &mut Rng, kind: HazardKind) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut sites, mut ahead) = (Vec::new(), 120.0);
    for id in 1..=5 {
        sites.push(HazardSite {
            id,
            kind,
            s: road.at(ahead),
            side: if rng.chance(0.5) { -1.0 } else { 1.0 },
            trigger: rng.range(HAZARD_TRIGGER_MIN, HAZARD_TRIGGER_MAX),
        });
        ahead += rng.range(130.0, 200.0);
    }
    let road = road.with_hazards(Hazards {
        sites,
        ..Hazards::default()
    });
    alone(subject, &road, rng).through(ahead, ahead / 15.0, fine)
}

fn falling_trees(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    sites(subject, rng, HazardKind::Tree)
}

fn boulders(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    sites(subject, rng, HazardKind::Rockfall)
}

fn bridges(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut bridges, mut ahead) = (Vec::new(), 130.0);
    for _ in 0..3 {
        let edge = ROAD_HALF_WIDTH - 2.0;
        let beam = rng.range(-edge, edge - BEAM_WIDTH);
        bridges.push(Bridge {
            s: road.at(ahead),
            length: rng.range(GAP_LENGTH_MIN, GAP_LENGTH_MAX),
            beam_min: beam,
            beam_max: beam + BEAM_WIDTH,
        });
        ahead += rng.range(150.0, 250.0);
    }
    let road = road.with_hazards(Hazards {
        bridges,
        ..Hazards::default()
    });
    alone(subject, &road, rng).through(ahead, ahead / 15.0, fine)
}

fn cliffs(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut world, mut ahead) = (road.world(), 100.0);
    for _ in 0..3 {
        let segment = (road.at(ahead) / SEGMENT_LENGTH as f64) as usize;
        world = world.with_cliff(segment, rng.range(CLIFF_DROP_MIN, CLIFF_DROP_MAX));
        ahead += rng.range(200.0, 300.0);
    }
    let road = road.with(world);
    let mut flown = 0;
    let mut c = alone(subject, &road, rng);
    c.through(ahead, ahead / 15.0, |c| {
        flown += c.happened(|e| matches!(e, Event::Launched { .. })) as u32;
        None
    })?;
    if flown < 3 {
        return Err(c.fail(format!(
            "flew off {flown} of 3 cliffs: it must be faster there"
        )));
    }
    Ok(())
}

fn ramps(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut ramps, mut ahead) = (Vec::new(), 100.0);
    for _ in 0..6 {
        ramps.push(Obstacle::ramp(road.at(ahead), rng.range(-4.5, 4.5)));
        ahead += rng.range(110.0, 170.0);
    }
    alone(subject, &strewn(road, ramps), rng).through(ahead, ahead / 15.0, fine)
}

fn cattle(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut stampedes, mut ahead) = (Vec::new(), 300.0);
    for id in 1..=2 {
        stampedes.push(Stampede {
            id,
            s: road.at(ahead),
            side: if rng.chance(0.5) { -1.0 } else { 1.0 },
            wide: rng.chance(STAMPEDE_WIDE_CHANCE),
            trigger: rng.range(STAMPEDE_TRIGGER_MIN, STAMPEDE_TRIGGER_MAX),
        });
        ahead += rng.range(350.0, 450.0);
    }
    let road = road.with_hazards(Hazards {
        stampedes,
        ..Hazards::default()
    });
    alone(subject, &road, rng).through(ahead, ahead / 15.0, fine)
}

/// Another rider in its line, whichever that is until 35 m before them, who
/// then stays there at `speed` (lying on the road if `on_foot`): 40 m past them within `limit` seconds.
fn in_its_line(
    subject: &Subject,
    rng: &mut Rng,
    speed: f32,
    on_foot: bool,
    limit: f32,
) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let x = rng.range(-3.5, 3.5);
    let mut c = Course::new(subject, &road, x, 1, rng.next_u64() as u32);
    let (mut s, mut over, aside) = (road.at(90.0), x, rng.range(-0.3, 0.3));
    c.place(1, s, over, speed);
    if on_foot {
        c.rider(1).knock_off();
    }
    while c.me().s < s + 40.0 {
        if s - c.me().s > 35.0 {
            over = c.me().x + aside;
        }
        if on_foot {
            let r = c.rider(1);
            (r.s, r.x, r.speed, r.stun, r.down_time) = (s, over, 0.0, 1.0, 0.0);
        } else {
            c.place(1, s, over, speed);
        }
        c.tick();
        s += (speed * c.ride.sim.dt) as f64;
        if let Some(what) = c.trouble() {
            return Err(c.fail(what));
        }
        if c.seconds() > limit {
            let behind = s - c.me().s;
            return Err(c.fail(format!(
                "not past them after {limit:.0} s: they are {behind:.0} m ahead"
            )));
        }
    }
    Ok(())
}

fn slower_horse(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    in_its_line(subject, rng, 12.0, false, 16.0)
}

fn standing_horse(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    in_its_line(subject, rng, 0.0, false, 12.0)
}

fn rider_on_foot(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    in_its_line(subject, rng, 0.0, true, 12.0)
}

fn slipstream(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Late);
    let x = rng.range(-3.0, 3.0);
    let mut c = Course::new(subject, &road, x, 1, rng.next_u64() as u32);
    let (mut s, over) = (road.at(rng.range(7.0, 10.0)), x + rng.range(-0.8, 0.8));
    let mut slung = false;
    while c.me().s < s + HORSE_LENGTH as f64 || !slung {
        c.place(1, s, over, GALLOP_SPEED);
        // Nobody kicks the one ahead off for a free road.
        c.rider(1).shield = 1.0;
        c.tick();
        s += (GALLOP_SPEED * c.ride.sim.dt) as f64;
        slung |= c.happened(|e| matches!(e, Event::Slingshot { .. }));
        if let Some(what) = c.trouble() {
            return Err(c.fail(what));
        }
        if c.seconds() > 40.0 {
            let what = if slung {
                "used its slingshot, but isn't past the horse ahead after 40 s"
            } else {
                "no slingshot in 40 s behind a horse"
            };
            return Err(c.fail(what));
        }
    }
    Ok(())
}

fn speed_pads(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut pads, mut ahead) = (Vec::new(), 90.0);
    for _ in 0..8 {
        pads.push(Obstacle::pad(road.at(ahead), rng.range(-4.5, 4.5)));
        ahead += rng.range(BONUS_GAP_MIN, 150.0);
    }
    debug_assert!(pads.iter().all(|p| p.kind == ObstacleKind::Pad));
    let mut taken = 0;
    let mut c = alone(subject, &strewn(road, pads), rng);
    c.through(ahead, ahead / 15.0, |c| {
        taken += c.happened(|e| matches!(e, Event::SpeedPad { .. })) as u32;
        None
    })?;
    if taken < 4 {
        return Err(c.fail(format!("took {taken} of 8 speed pads")));
    }
    Ok(())
}

fn orbs(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let (mut orbs, mut ahead) = (Vec::new(), 80.0);
    for row in 0..5 {
        let skip = rng.range_usize(0, 3);
        for (lane, x) in ORB_LANES.into_iter().enumerate() {
            // One or two of the four lanes.
            if lane == skip || lane == (skip + 2) % 4 && rng.chance(0.5) {
                orbs.push(Orb {
                    id: row * 4 + lane as u32,
                    s: road.at(ahead),
                    x,
                });
            }
        }
        ahead += rng.range(90.0, 130.0);
    }
    let world = road.world().with_orbs(orbs);
    let road = road.with(world);
    let mut picked = 0;
    let mut c = alone(subject, &road, rng);
    c.through(ahead, ahead / 15.0, |c| {
        picked += c.happened(|e| matches!(e, Event::SpellPicked { .. })) as u32;
        None
    })?;
    if picked == 0 {
        return Err(c.fail("picked up no orb in five rows"));
    }
    Ok(())
}

fn spells(subject: &Subject, rng: &mut Rng, k: usize) -> Result<(), Failure> {
    let spell = Spell::ALL[k % Spell::ALL.len()];
    let road = Road::new(rng, When::Any);
    let mut c = Course::new(subject, &road, 0.0, 3, rng.next_u64() as u32);
    c.rider(0).held = Some(spell);
    // One ahead (far off when wind would help), one beside, one behind.
    let ahead = if spell == Spell::Wind { 100.0 } else { 25.0 };
    let aside = if rng.chance(0.5) { -2.2 } else { 2.2 };
    while !c.happened(|e| matches!(e, Event::SpellCast { .. })) {
        let (s, x, speed) = (c.me().s, c.me().x, c.me().speed);
        c.place(1, s + ahead, x + 0.5, speed);
        if spell != Spell::Wind {
            c.place(2, s - 1.0, x + aside, speed);
            c.place(3, s - 12.0, x, speed);
        }
        for k in 1..4 {
            c.rider(k).shield = 1.0;
        }
        c.tick();
        if let Some(what) = c.trouble() {
            return Err(c.fail(what));
        }
        if c.seconds() > 20.0 {
            return Err(c.fail(format!("didn't cast {} in 20 s", spell.name())));
        }
    }
    Ok(())
}

fn kicks(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    const MINUTES: f32 = 1.8;
    let road = Road::new(rng, When::Any);
    let mut c = Course::new(subject, &road, 0.0, 1, rng.next_u64() as u32);
    let (mut side, mut kicks) = (1.0, 0);
    while c.seconds() < MINUTES * 60.0 {
        // On the side with more road.
        let (s, x, speed) = (c.me().s, c.me().x, c.me().speed);
        if x.abs() > 3.0 {
            side = -x.signum();
        }
        c.place(1, s - 0.4, x + side * 1.8, speed);
        c.rider(1).shield = 1.0;
        c.tick();
        kicks += c.happened(|e| matches!(e, Event::KickStarted { .. })) as u32;
        if let Some(what) = c.trouble() {
            return Err(c.fail(what));
        }
    }
    if kicks == 0 {
        return Err(c.fail("never kicked the rider beside it"));
    }
    if kicks as f32 > 45.0 * MINUTES {
        return Err(c.fail(format!(
            "kicked {:.0} times a minute",
            kicks as f32 / MINUTES
        )));
    }
    Ok(())
}

fn after_a_fall(subject: &Subject, rng: &mut Rng, _: usize) -> Result<(), Failure> {
    let road = Road::new(rng, When::Any);
    let x = rng.range(-6.5, 6.5);
    let mut c = Course::new(subject, &road, x, 0, rng.next_u64() as u32);
    c.rider(0).knock_off();
    while !c.me().is_mounted() || c.me().speed < 20.0 {
        c.tick();
        if let Some(what) = c.trouble() {
            return Err(c.fail(what));
        }
        if c.seconds() > 15.0 {
            return Err(c.fail("not galloping again 15 s after a fall"));
        }
    }
    Ok(())
}
