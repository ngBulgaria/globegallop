use super::*;
use crate::hazards::HazardKind;
use crate::magic::{EntityKind, Orb, Standing};
use crate::obstacles::Obstacle;
use crate::obstacles::widest_gap;
use crate::rider::Mode;
use crate::world::{ROAD_EDGE, ROAD_HALF_WIDTH, Segment};

fn straight_sim() -> Sim {
    let world = World::from_segments(vec![
        Segment {
            curve: 0.0,
            height: 0.0
        };
        400
    ]); // 2 km
    Sim::new(world, 1, 20)
}

/// Riders cruising at trot at the given spots (every rider is set to
/// trot pace again); returns their ids.
fn riders(sim: &mut Sim, at: &[(f64, f32)]) -> Vec<u32> {
    let ids = at.iter().map(|&(s, x)| sim.add_rider_at(s, x)).collect();
    pace_all(sim, TROT_SPEED);
    ids
}

/// Every rider at `speed`, held there by the brake (see `Rider::hold_pace`).
fn pace_all(sim: &mut Sim, speed: f32) {
    for r in &mut sim.riders {
        r.speed = speed;
        r.hold_pace(speed);
    }
}

/// One rider at `speed`, held there.
fn pace(sim: &mut Sim, i: usize, speed: f32) {
    sim.riders[i].speed = speed;
    sim.riders[i].hold_pace(speed);
}

fn pair(sim: &mut Sim, a: (f64, f32), b: (f64, f32)) -> (u32, u32) {
    let ids = riders(sim, &[a, b]);
    (ids[0], ids[1])
}

/// No buttons, no steering: riders keep the pace they hold (trot, from
/// `riders`).
fn trot() -> Input {
    Input::default()
}

fn with(buttons: u8, steer: i8) -> Input {
    Input { buttons, steer }
}

/// Rider 0 presses `first` on the first tick; everyone trots for 20 more
/// (long enough for a kick to land and a jump to come down).
fn press_and_wait(sim: &mut Sim, first: Input) -> Vec<Event> {
    let n = sim.riders.len();
    let mut inputs = vec![trot(); n];
    inputs[0] = first;
    let mut all = sim.step(&inputs);
    for _ in 0..20 {
        all.extend(sim.step(&vec![trot(); n]));
    }
    all
}

fn kick_and_wait(sim: &mut Sim) -> Vec<Event> {
    press_and_wait(sim, with(Input::KICK, 0))
}

fn was_hit(events: &[Event]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            Event::Unseat {
                how: UnseatHow::Kick,
                ..
            }
        )
    })
}

fn unseated(events: &[Event], by: u32, victim: u32, how: UnseatHow) -> bool {
    events.iter().any(|e| {
        matches!(*e, Event::Unseat { by: b, victim: v, how: h, .. }
            if b == by && v == victim && h == how)
    })
}

fn kick_started(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::KickStarted { .. }))
}

#[test]
fn side_kick_hits_alongside_on_either_side() {
    // Level, a lane over, a head ahead, or overlapping by more than half a
    // horse behind: all beside you.
    for other in [
        (100.5, 1.6),
        (100.5, -1.6),
        (100.4, 1.0),
        (98.8, -0.8),
        (98.5, 1.2),
        (100.0, 2.8),
    ] {
        let mut sim = straight_sim();
        let (a, b) = pair(&mut sim, (100.0, 0.0), other);
        let events = kick_and_wait(&mut sim);
        assert!(unseated(&events, a, b, UnseatHow::Kick), "{other:?}");
        assert_eq!(sim.rider(b).unwrap().mode, Mode::Fallen);
        assert!(sim.rider(a).unwrap().is_mounted());
    }
}

#[test]
fn side_kick_misses_in_your_line_too_far_ahead_and_behind() {
    for other in [
        // In your line (in front, behind or on top of you).
        (100.0, 0.4),
        (101.0, 0.5),
        (99.0, -0.3),
        // Too far out.
        (100.0, 3.2),
        // Ahead or behind, not beside.
        (96.0, 1.5),
        (104.0, 1.5),
        (101.8, 1.5),
        (98.2, -1.5),
        // A kicker more than a head behind can't reach: you only get kicked
        // by riders you can see.
        (100.8, 1.5),
        (101.3, -1.0),
    ] {
        let mut sim = straight_sim();
        pair(&mut sim, (100.0, 0.0), other);
        assert!(!was_hit(&kick_and_wait(&mut sim)), "{other:?}");
    }
}

#[test]
fn a_kick_at_the_rider_on_screen_counts_within_the_leeway() {
    let kick = [with(Input::KICK, 0), trot()];
    // B is 2.2 m behind on the server (out of reach) but was beside A on
    // A's screen: the claim is taken, and aims the kick at B's side.
    let mut sim = straight_sim();
    let (a, b) = pair(&mut sim, (100.0, 0.0), (97.8, -1.5));
    let events = sim.step_claimed(&kick, &[Some(b), None]);
    assert!(unseated(&events, a, b, UnseatHow::Kick));
    assert_eq!(sim.riders[0].kick_side, -1.0);
    // Without the claim it is a miss.
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (97.8, -1.5));
    assert!(!was_hit(&sim.step(&kick)));
    // Beyond the leeway, more than a head ahead (no leeway that way), in
    // A's line, in the air, or A itself: the claim is ignored (and nobody
    // else is in reach).
    for (other, airborne, claim_self) in [
        ((97.0, 1.5), false, false),
        ((100.7, 1.5), false, false),
        ((100.5, 0.2), false, false),
        ((100.0, 1.5), true, false),
        ((110.0, 1.5), false, true),
    ] {
        let mut sim = straight_sim();
        let (a, b) = pair(&mut sim, (100.0, 0.0), other);
        sim.riders[1].airborne = airborne;
        let claim = if claim_self { a } else { b };
        let events = sim.step_claimed(&kick, &[Some(claim), None]);
        assert!(!was_hit(&events), "{other:?}");
    }
}

#[test]
fn side_kick_works_far_down_the_road() {
    let mut sim = Sim::new(World::generate(2), 1, 20);
    let far = 8_000_000.0; // 8,000 km
    let (_, b) = pair(&mut sim, (far + 0.3, 0.0), (far - 0.5, 1.5));
    assert!(was_hit(&kick_and_wait(&mut sim)));
    assert!(!sim.rider(b).unwrap().is_mounted());
}

#[test]
fn kick_aims_at_the_occupied_side() {
    for (dx, side) in [(1.5, 1.0), (-1.5, -1.0)] {
        let mut sim = straight_sim();
        pair(&mut sim, (100.0, 0.0), (100.0, dx));
        // Steering the other way does not matter: someone is in reach.
        assert_eq!(sim.kick_aim(0, -side), side);
    }
}

#[test]
fn kick_aims_at_the_closer_of_two() {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (100.0, 2.2), (100.5, -1.2)]);
    assert_eq!(sim.kick_aim(0, 1.0), -1.0);
    let events = kick_and_wait(&mut sim);
    let victim = sim.riders[2].id;
    assert!(unseated(&events, sim.riders[0].id, victim, UnseatHow::Kick));
    assert!(sim.riders[1].is_mounted());
}

#[test]
fn kick_with_a_tie_or_nobody_goes_the_steering_side() {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (100.0, 1.5), (100.0, -1.5)]);
    assert_eq!(sim.kick_aim(0, 0.5), 1.0);
    assert_eq!(sim.kick_aim(0, -0.5), -1.0);

    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 2.0), (500.0, 0.0)]);
    assert_eq!(sim.kick_aim(0, -1.0), -1.0);
    assert_eq!(sim.kick_aim(0, 1.0), 1.0);
    // No steering: toward the road centre.
    assert_eq!(sim.kick_aim(0, 0.0), -1.0);
}

#[test]
fn a_miss_still_has_a_cooldown() {
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (500.0, 0.0));
    let kick = with(Input::KICK, 0);
    let e1 = sim.step(&[kick, trot()]);
    let e2 = sim.step(&[kick, trot()]);
    assert!(kick_started(&e1));
    assert!(!kick_started(&e2));
    for _ in 0..20 {
        sim.step(&[trot(), trot()]);
    }
    assert!(kick_started(&sim.step(&[kick, trot()])));
}

#[test]
fn fallen_riders_cannot_kick_or_be_kicked() {
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
    sim.riders[1].knock_off();
    assert!(!was_hit(&kick_and_wait(&mut sim)));

    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
    sim.riders[0].knock_off();
    assert!(!kick_started(&kick_and_wait(&mut sim)));
}

#[test]
fn kicks_land_at_once_but_not_on_a_rider_in_the_air() {
    let mut sim = straight_sim();
    let (a, b) = pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
    let events = sim.step(&[with(Input::KICK, 0), trot()]);
    assert!(unseated(&events, a, b, UnseatHow::Kick));

    let mut sim = straight_sim();
    let (_, b) = pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
    // The other rider is already in the air when the kick comes.
    let mut events = sim.step(&[trot(), with(Input::JUMP, 0)]);
    events.extend(sim.step(&[with(Input::KICK, 0), trot()]));
    for _ in 0..8 {
        events.extend(sim.step(&[trot(), trot()]));
    }
    assert!(events.contains(&Event::JumpStarted { rider: b }));
    assert!(!was_hit(&events));
    assert!(sim.rider(b).unwrap().is_mounted());
}

#[test]
fn landing_on_a_rider_unseats_them() {
    let mut sim = straight_sim();
    // Jumper 6 m behind at gallop closes in on a trotter during the jump.
    let (a, b) = pair(&mut sim, (94.0, 0.0), (100.0, 0.3));
    pace(&mut sim, 0, GALLOP_SPEED);
    pace(&mut sim, 1, CANTER_SPEED);
    let jump = Input {
        buttons: Input::JUMP,
        ..trot()
    };
    let canter = trot();
    let mut events = sim.step(&[jump, canter]);
    for _ in 0..15 {
        events.extend(sim.step(&[trot(), canter]));
    }
    assert!(unseated(&events, a, b, UnseatHow::Landing), "{events:?}");
    assert!(!sim.rider(b).unwrap().is_mounted());
    assert!(sim.rider(a).unwrap().is_mounted());
}

#[test]
fn landing_clear_of_riders_hurts_nobody() {
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (100.0, 3.0));
    let events = press_and_wait(&mut sim, with(Input::JUMP, 0));
    assert!(!events.iter().any(|e| matches!(e, Event::Unseat { .. })));
    assert!(sim.riders.iter().all(|r| r.is_mounted()));
}

fn runner_and_galloper(sim: &mut Sim) -> (u32, u32) {
    let (runner, horse) = pair(sim, (100.0, 0.0), (90.0, 0.0));
    sim.riders[0].knock_off();
    sim.riders[0].speed = 0.0;
    sim.riders[0].stun = 0.0;
    sim.riders[0].horse_s = 160.0; // far ahead: keeps running
    pace(sim, 1, GALLOP_SPEED);
    (runner, horse)
}

#[test]
fn galloping_over_a_running_rider_tramples_them() {
    let mut sim = straight_sim();
    let (runner, horse) = runner_and_galloper(&mut sim);
    let gallop = trot();
    let mut events = Vec::new();
    for _ in 0..20 {
        events.extend(sim.step(&[trot(), gallop]));
    }
    assert!(events.contains(&Event::Trampled {
        rider: runner,
        by: horse
    }));
}

#[test]
fn jumping_over_a_running_rider_does_not_trample() {
    let mut sim = straight_sim();
    runner_and_galloper(&mut sim);
    // The galloper closes 19 m/s on a runner 10 m ahead (reach at ~0.45 s):
    // take off at 0.35 s and fly over.
    let gallop = trot();
    let mut events = Vec::new();
    for t in 0..20 {
        let mine = if t == 6 {
            Input {
                buttons: Input::JUMP,
                ..gallop
            }
        } else {
            gallop
        };
        events.extend(sim.step(&[trot(), mine]));
        if t > 6 && !sim.riders[1].airborne {
            break; // landed past the runner
        }
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::JumpStarted { .. }))
    );
    assert!(
        !events.iter().any(|e| matches!(e, Event::Trampled { .. })),
        "{events:?}"
    );
}

#[test]
fn respawns_behind_their_herd_after_five_seconds_down() {
    let mut sim = straight_sim();
    let (a, _) = pair(&mut sim, (100.0, 0.0), (150.0, 0.0));
    sim.riders[0].knock_off();
    sim.riders[0].stun = 100.0; // never gets up in time
    let mut respawned_at = None;
    for t in 1..=120 {
        let events = sim.step(&[trot(), trot()]);
        if events.contains(&Event::Respawned { rider: a }) {
            respawned_at = Some(t);
            break;
        }
    }
    let t = respawned_at.expect("no respawn") as f32 * sim.dt;
    assert!((t - RESPAWN_AFTER).abs() < 0.1, "respawned after {t} s");
    let (r, other) = (&sim.riders[0], &sim.riders[1]);
    assert!(r.is_mounted());
    let behind = signed_delta(r.s, other.s);
    assert!(
        (SPAWN_BEHIND_MIN - 1.0..=SPAWN_BEHIND_MAX + 1.0).contains(&behind),
        "{behind}"
    );

    // Riding alone (the other 900 m away): back where they were, not
    // moved up to the other rider.
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (1000.0, 0.0));
    sim.riders[0].knock_off();
    sim.riders[0].speed = 0.0;
    let fell_at = sim.riders[0].s;
    let (s, _) = sim.rejoin_point(0);
    let back = signed_delta(s, fell_at);
    assert!(
        (SPAWN_BEHIND_MIN - 1.0..=SPAWN_BEHIND_MAX + 11.0).contains(&back),
        "{back}"
    );
}

#[test]
fn a_fall_keeps_you_with_a_herd_that_rode_on_out_of_reach() {
    // Three riders 20 m apart at full speed; the last one is kicked off
    // and lies there. In 5 s the other two ride 110 m on, more than a
    // herd gap: the fresh horse still comes behind them, not behind
    // where the fallen rider lay.
    let mut sim = straight_sim();
    for k in 0..3 {
        let id = sim.add_rider_at(100.0 + k as f64 * 20.0, 0.0);
        let i = sim.index_of(id).unwrap();
        sim.riders[i].speed = GALLOP_SPEED;
    }
    let fallen = sim.riders[0].id;
    sim.step(&[Input::default(); 3]);
    sim.riders[0].knock_off();
    sim.riders[0].stun = 100.0;
    // The fall is seen on the next step.
    let full = [Input::default(); 3];
    let mut respawned = false;
    for _ in 0..120 {
        if sim
            .step(&full)
            .contains(&Event::Respawned { rider: fallen })
        {
            respawned = true;
            break;
        }
    }
    assert!(respawned);
    let tail = sim.riders[1].s;
    let behind = signed_delta(sim.riders[0].s, tail);
    assert!(
        (SPAWN_BEHIND_MIN - 1.0..=SPAWN_BEHIND_MAX + 11.0).contains(&behind),
        "{behind} m behind the herd's tail"
    );
}

#[test]
fn spawning_prefers_groups() {
    let world = World::generate(4);
    let mut sim = Sim::new(world, 9, 20);
    for k in 0..5 {
        sim.add_rider_at(5000.0 + k as f64 * 5.0, 0.0);
    }
    sim.add_rider_at(15_000.0, 0.0);
    let near_group = (0..200)
        .filter(|_| {
            let (s, _) = sim.spawn_point(None);
            signed_delta(s, 5000.0).abs() < 100.0
        })
        .count();
    // Always behind the group, never the loner.
    assert_eq!(near_group, 200);
}

#[test]
fn spawns_avoid_rocks_and_mud() {
    let world = World::generate(6);
    let mut sim = Sim::new(world, 2, 20);
    sim.add_rider_at(0.0, 0.0);
    let mut moved = 0;
    for k in 0..2000 {
        let at = k as f64 * 10.0;
        let (s, x) = sim.behind_point(at);
        let wanted = signed_delta(s, at);
        if wanted > SPAWN_BEHIND_MAX + 0.01 {
            moved += 1;
        }
        for o in sim.world.obstacles_near(s - 0.5, SPAWN_CLEAR_AHEAD) {
            let (lo, hi) = o.blocked();
            assert!(x < lo || x > hi, "spawn at {s}, {x} into {o:?}");
        }
    }
    // Mostly a change of lane is enough.
    assert!(moved < 100, "{moved} spawns moved back");
}

#[test]
fn spawn_with_nobody_around_is_random_but_valid() {
    let mut sim = straight_sim();
    let id = sim.spawn_rider();
    let r = sim.rider(id).unwrap();
    assert!(r.s >= SPAWN_START_MIN as f64 - 50.0 && r.s <= SPAWN_START_MAX as f64);
    assert!(r.x.abs() <= SPAWN_HALF_WIDTH);
}

#[test]
fn unseat_scores_points_plus_a_bounty_and_ends_the_victims_streak() {
    for (how, first) in [
        (UnseatHow::Kick, with(Input::KICK, 0)),
        (UnseatHow::Landing, with(Input::JUMP, 0)),
    ] {
        let mut sim = straight_sim();
        let target = if how == UnseatHow::Kick {
            (100.0, 1.5)
        } else {
            (100.6, 0.2) // landing: the target ends up under us
        };
        let (a, b) = pair(&mut sim, (100.0, 0.0), target);
        sim.riders[0].streak = 10.0;
        sim.riders[1].streak = 401.0;
        let events = press_and_wait(&mut sim, first);
        let unseat = events
            .iter()
            .find(|e| matches!(e, Event::Unseat { .. }))
            .copied();
        assert_eq!(
            unseat,
            Some(Event::Unseat {
                by: a,
                victim: b,
                how,
                points: 50,
                bounty: 100,
            }),
            "{how:?}"
        );
        let (attacker, victim) = (sim.rider(a).unwrap(), sim.rider(b).unwrap());
        // 10 + 50 + 100, plus a little distance ridden since.
        assert!(
            attacker.streak >= 160.0 && attacker.streak < 170.0,
            "{}",
            attacker.streak
        );
        assert_eq!(attacker.unseats, 1);
        assert_eq!(victim.streak, 0.0);
    }
}

#[test]
fn falling_off_the_road_ends_the_streak_and_scores_for_nobody() {
    let mut sim = straight_sim();
    let ids = riders(&mut sim, &[(100.0, ROAD_EDGE - 0.3), (104.0, 0.0)]);
    pace(&mut sim, 0, GALLOP_SPEED);
    sim.riders[0].streak = 300.0;
    let out = Input {
        steer: 127,
        ..trot()
    };
    let events: Vec<Event> = (0..10).flat_map(|_| sim.step(&[out, trot()])).collect();
    assert!(events.contains(&Event::FellOffRoad { rider: ids[0] }));
    assert_eq!(sim.riders[0].streak, 0.0);
    assert_eq!(sim.riders[1].unseats, 0);
    assert!(sim.riders[1].streak < 10.0);
}

#[test]
fn the_wake_is_strongest_dead_centre_behind_a_grounded_rider() {
    let wake = |me: (f64, f32), others: &[(f64, f32)]| {
        let mut sim = straight_sim();
        let mut all = vec![me];
        all.extend_from_slice(others);
        riders(&mut sim, &all);
        sim.wake(0)
    };
    // Dead centre (within 0.4 m) from 1 m to 6 m behind: full.
    for other in [(101.0, 0.0), (104.0, 0.3), (106.0, -0.4)] {
        assert_eq!(wake((100.0, 0.0), &[other]), 255, "{other:?}");
    }
    // Sideways it fades out by 1.6 m: half way is about half.
    assert_eq!(wake((100.0, 0.0), &[(104.0, 1.0)]), 128);
    assert_eq!(wake((100.0, 0.0), &[(104.0, 1.6)]), 0);
    // Along the road: fades from 6 m to 12 m, and under 1 m.
    assert_eq!(wake((100.0, 0.0), &[(109.0, 0.0)]), 128);
    assert_eq!(wake((100.0, 0.0), &[(112.0, 0.0)]), 0);
    assert!(wake((100.0, 0.0), &[(100.65, 0.0)]) < 140);
    assert_eq!(wake((100.0, 0.0), &[(100.2, 0.0)]), 0);
    // Not behind you, and the best wake counts, not the sum.
    assert_eq!(wake((100.0, 0.0), &[(96.0, 0.0)]), 0);
    assert_eq!(wake((100.0, 0.0), &[(104.0, 1.0), (105.0, 1.0)]), 128);
    assert_eq!(wake((100.0, 0.0), &[(109.0, 0.0), (104.0, 1.0)]), 128);
    // Far down the road.
    let mut sim = straight_sim();
    riders(&mut sim, &[(4_000_000.0, 0.0), (4_000_004.0, 0.0)]);
    assert_eq!(sim.wake(0), 255);
    // None behind a fallen rider (or their loose horse) or a jumping one,
    // and none while jumping yourself.
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (104.0, 0.0)]);
    sim.riders[1].knock_off();
    assert_eq!(sim.wake(0), 0);
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (104.0, 0.0)]);
    sim.riders[1].airborne = true;
    assert_eq!(sim.wake(0), 0);
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (104.0, 0.0)]);
    sim.riders[0].airborne = true;
    assert_eq!(sim.wake(0), 0);
}

#[test]
fn steering_out_of_a_wake_fires_a_slingshot_event() {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (106.0, 0.0)]);
    let ahead = trot();
    pace_all(&mut sim, GALLOP_SPEED);
    // Hold the wake (braking a little to stay behind), then steer out.
    sim.riders[0].hold_pace(GALLOP_SPEED * 5.0 / 6.0);
    let mut fired = false;
    for t in 0..80 {
        let behind = if t < 40 {
            Input::default()
        } else {
            Input {
                steer: 127,
                ..Default::default()
            }
        };
        if t == 40 {
            sim.riders[0].hold_pace(GALLOP_SPEED);
        }
        let events = sim.step(&[behind, ahead]);
        if events.contains(&Event::Slingshot {
            rider: sim.riders[0].id,
        }) {
            assert!(t >= 40, "fired at {t}");
            fired = true;
            break;
        }
    }
    assert!(fired);
    assert!(sim.riders[0].slingshot > 0.0);
}

#[test]
fn the_slipstream_closes_the_gap_in_the_sim() {
    let mut sim = straight_sim();
    // (Nobody further ahead, so no pull on the rider in front.)
    riders(&mut sim, &[(100.0, 0.0), (110.0, 0.0)]);
    let gallop = trot();
    pace_all(&mut sim, GALLOP_SPEED);
    for _ in 0..20 {
        sim.step(&[gallop, gallop]);
    }
    // The rider behind is faster than the one in front.
    assert!(sim.riders[0].speed > sim.riders[1].speed + 1.0);
}

#[test]
fn pull_grows_with_the_gap_ahead_and_is_capped() {
    let pull_with = |others: &[(f64, f32)]| {
        let mut sim = straight_sim();
        let mut all = vec![(100.0, 0.0)];
        all.extend_from_slice(others);
        riders(&mut sim, &all);
        sim.pull(0)
    };
    // Someone close ahead: no pull.
    assert_eq!(pull_with(&[(120.0, 0.0)]), 1.0);
    // Grows with the gap to the nearest rider ahead.
    let near = pull_with(&[(160.0, 0.0), (1000.0, 0.0)]);
    let far = pull_with(&[(250.0, 0.0), (1050.0, 0.0)]);
    assert!(near > 1.0 && far > near, "{near} {far}");
    let t = (60.0 - PULL_START) / (PULL_FULL - PULL_START);
    assert!((near - (1.0 + PULL_MAX * t)).abs() < 1e-5);
    // Someone close behind doesn't switch it off.
    assert_eq!(pull_with(&[(160.0, 0.0), (95.0, 0.0)]), near);
    // Capped.
    assert_eq!(pull_with(&[(900.0, 0.0)]), 1.0 + PULL_MAX);
    // Nobody else at all: no pull.
    assert_eq!(pull_with(&[]), 1.0);
}

#[test]
fn isolated_riders_catch_up_with_the_pull() {
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (900.0, 0.0));
    pace(&mut sim, 0, GALLOP_SPEED);
    let gallop = trot();
    for _ in 0..80 {
        sim.step(&[gallop, trot()]);
    }
    assert!(sim.riders[0].speed > GALLOP_SPEED * 1.2);
}

#[test]
fn gaps_to_the_nearest_riders() {
    let mut sim = straight_sim();
    riders(
        &mut sim,
        &[(1010.0, 0.0), (1060.0, 0.0), (970.0, 0.0), (1500.0, 0.0)],
    );
    let (ahead, behind) = sim.gaps(0);
    assert!((ahead.unwrap() - 50.0).abs() < 1e-3);
    assert!((behind.unwrap() - 40.0).abs() < 1e-3);
    // Nobody behind the rearmost.
    assert_eq!(sim.gaps(2).1, None);
    let mut alone = straight_sim();
    alone.add_rider_at(5.0, 0.0);
    assert_eq!(alone.gaps(0), (None, None));
}

#[test]
fn far_riders_are_summoned_back_behind_the_players_herd() {
    let world = World::generate(4);
    let mut sim = Sim::new(world, 9, 20);
    riders(
        &mut sim,
        &[
            (1000.0, 0.0),
            (980.0, 0.0),
            (2500.0, 0.0),
            (3500.0, 0.0),
            (18_500.0, 0.0),
        ],
    );
    sim.riders[4].knock_off();
    sim.summon_back(0);
    // Within the leash: left alone (the one 1.5 km ahead too).
    assert_eq!(sim.riders[1].s, 980.0);
    assert_eq!(sim.riders[2].s, 2500.0);
    // 2.5 km and 17.5 km ahead: behind the herd's tail (980 m), on a
    // fresh horse.
    for r in &sim.riders[3..] {
        let behind = signed_delta(r.s, 980.0);
        assert!(
            (SPAWN_BEHIND_MIN - 1.0..=SPAWN_BEHIND_MAX + 51.0).contains(&behind),
            "{behind}"
        );
        assert!(r.is_mounted());
    }
}

#[test]
fn behind_points_land_behind_the_tail() {
    let mut sim = straight_sim();
    for _ in 0..20 {
        let (s, x) = sim.behind_point(1000.0);
        let d = signed_delta(s, 1000.0);
        assert!((SPAWN_BEHIND_MIN..=SPAWN_BEHIND_MAX).contains(&d), "{d}");
        assert!(x.abs() <= SPAWN_HALF_WIDTH);
    }
}

#[test]
fn luck_for_the_back_of_a_herd() {
    let mut sim = straight_sim();
    // A herd of six: the back two (100, 120 m) are in the back third.
    riders(
        &mut sim,
        &[
            (100.0, 0.0),
            (120.0, 0.0),
            (140.0, 0.0),
            (160.0, 0.0),
            (180.0, 0.0),
            (200.0, 0.0),
        ],
    );
    let back: Vec<bool> = (0..6).map(|i| sim.at_back_of_herd(i)).collect();
    assert_eq!(back, vec![true, true, false, false, false, false]);
    assert_eq!(sim.standing(0), Standing::FarBehind);
    assert_eq!(sim.standing(3), Standing::Normal);
    assert_eq!(sim.slip_luck(0), LUCK_SLIP_FACTOR);
    assert_eq!(sim.slip_luck(5), 1.0);
    // Two riders aren't a herd big enough for luck.
    let mut pair_sim = straight_sim();
    riders(&mut pair_sim, &[(100.0, 0.0), (120.0, 0.0)]);
    assert!(!pair_sim.at_back_of_herd(0));
}

#[test]
fn falling_off_the_road_is_reported() {
    let mut sim = straight_sim();
    let id = sim.add_rider_at(100.0, ROAD_EDGE - 0.3);
    sim.riders[0].speed = GALLOP_SPEED;
    let out = Input {
        steer: 127,
        ..trot()
    };
    let events: Vec<Event> = (0..10).flat_map(|_| sim.step(&[out])).collect();
    assert!(events.contains(&Event::FellOffRoad { rider: id }));
}

// ---- Magic ----------------------------------------------------------------

/// A straight 2 km road with one row of orbs at 200 m.
fn orb_sim() -> Sim {
    let orbs = ORB_LANES
        .iter()
        .enumerate()
        .map(|(k, &x)| Orb {
            id: k as u32,
            s: 200.0,
            x,
        })
        .collect();
    let world = straight_sim().world.with_orbs(orbs);
    Sim::new(world, 1, 20)
}

fn picked(events: &[Event], id: u32) -> Option<Spell> {
    events.iter().find_map(|e| match *e {
        Event::SpellPicked { rider, spell } if rider == id => Some(spell),
        _ => None,
    })
}

/// Everyone trots for `ticks` ticks.
fn trot_for(sim: &mut Sim, ticks: usize) -> Vec<Event> {
    let n = sim.riders.len();
    (0..ticks)
        .flat_map(|_| sim.step(&vec![trot(); n]))
        .collect()
}

#[test]
fn riding_through_an_orb_fills_an_empty_slot_only() {
    let mut sim = orb_sim();
    // Two riders in lane 1, one behind the other, and one in lane 0
    // who already holds a spell.
    let ids = riders(&mut sim, &[(195.0, -1.5), (190.0, -1.5), (195.0, -4.5)]);
    sim.riders[2].held = Some(Spell::Wind);
    let events = trot_for(&mut sim, 20);
    let spell = picked(&events, ids[0]).expect("first through gets a spell");
    assert_eq!(sim.riders[0].held, Some(spell));
    // The orb is gone for the rider just behind…
    assert!(picked(&events, ids[1]).is_none());
    assert!(sim.riders[1].held.is_none());
    assert!(!sim.orb_available(1));
    // …and a full slot leaves the orb where it is.
    assert!(picked(&events, ids[2]).is_none());
    assert_eq!(sim.riders[2].held, Some(Spell::Wind));
    assert!(sim.orb_available(0));
    assert_eq!(sim.taken_orbs().collect::<Vec<_>>(), vec![1]);
}

#[test]
fn a_fast_rider_cannot_skip_over_an_orb() {
    let mut sim = orb_sim();
    let id = sim.add_rider_at(190.0, 4.5);
    sim.riders[0].speed = GALLOP_SPEED * 1.3;
    let gallop = trot();
    let events: Vec<Event> = (0..20).flat_map(|_| sim.step(&[gallop])).collect();
    assert!(picked(&events, id).is_some());
}

#[test]
fn a_taken_orb_comes_back_after_5_to_8_seconds() {
    for seed in 0..20 {
        let mut sim = orb_sim();
        sim.seed = seed;
        riders(&mut sim, &[(198.0, -1.5)]);
        let mut gone = 0;
        for _ in 0..20 * 10 {
            sim.step(&[trot()]);
            if !sim.orb_available(1) {
                gone += 1;
            }
        }
        let secs = gone as f32 / 20.0;
        assert!(
            (ORB_RESPAWN_MIN - 0.1..=ORB_RESPAWN_MAX + 0.1).contains(&secs),
            "seed {seed}: {secs} s"
        );
    }
}

#[test]
fn spell_choice_is_deterministic_and_weighted_by_standing() {
    let pick = |seed: u64, streak: f64, rival_at: f64| {
        let mut sim = orb_sim();
        sim.seed = seed;
        riders(&mut sim, &[(198.0, -1.5), (rival_at, 5.0)]);
        sim.riders[0].streak = streak;
        sim.riders[1].streak = 150.0;
        assert_eq!(sim.riders[0].held, None);
        picked(&trot_for(&mut sim, 10), sim.riders[0].id).unwrap()
    };
    // Same seed and situation, same spell.
    assert_eq!(pick(5, 0.0, 210.0), pick(5, 0.0, 210.0));
    let count = |streak, rival_at, spell| {
        (0..400)
            .filter(|&s| pick(s, streak, rival_at) == spell)
            .count()
    };
    // Far behind (rival 400 m ahead): mostly Wind Gallop.
    assert!(count(0.0, 600.0, Spell::Wind) > 220);
    // The leader (top streak in view): few Thunder Kicks.
    let leader = count(500.0, 210.0, Spell::Thunder);
    let normal = count(0.0, 210.0, Spell::Thunder);
    assert!(leader * 2 < normal, "leader {leader}, normal {normal}");
    assert_eq!(sim_standing(500.0, 210.0), Standing::Leader);
    assert_eq!(sim_standing(0.0, 210.0), Standing::Normal);
    assert_eq!(sim_standing(0.0, 600.0), Standing::FarBehind);
}

fn sim_standing(streak: f64, rival_at: f64) -> Standing {
    let mut sim = straight_sim();
    riders(&mut sim, &[(198.0, 0.0), (rival_at, 5.0)]);
    sim.riders[0].streak = streak;
    sim.riders[1].streak = 150.0;
    sim.standing(0)
}

/// Rider 0 casts its held spell this tick (everyone else trots).
fn cast(sim: &mut Sim) -> Vec<Event> {
    let n = sim.riders.len();
    let mut inputs = vec![trot(); n];
    inputs[0] = with(Input::MAGIC, 0);
    sim.step(&inputs)
}

/// Rider 0 casts a held lasso at rider 1, `ahead` metres ahead
/// (both trotting; rider 1 presses `theirs` on that tick); the events
/// over the next 2.5 s (it gets there well within that).
fn lasso_at(seed: u64, ahead: f64, setup: impl Fn(&mut Sim)) -> (Sim, Vec<Event>) {
    lasso_with(seed, ahead, setup, trot())
}

fn lasso_with(seed: u64, ahead: f64, setup: impl Fn(&mut Sim), theirs: Input) -> (Sim, Vec<Event>) {
    let mut sim = straight_sim();
    sim.seed = seed;
    pair(&mut sim, (100.0, 0.0), (100.0 + ahead, 1.0));
    sim.riders[0].held = Some(Spell::Lasso);
    setup(&mut sim);
    let mut events = sim.step(&[with(Input::MAGIC, 0), theirs]);
    events.extend(trot_for(&mut sim, 50));
    (sim, events)
}

fn lasso_hits(events: &[Event]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            Event::Unseat {
                how: UnseatHow::Lasso,
                ..
            }
        )
    })
}

#[test]
fn a_lasso_hits_the_rider_ahead_more_often_the_closer_they_are() {
    let rate = |ahead: f64| {
        let hits = (0..300)
            .filter(|&seed| {
                let (sim, events) = lasso_at(seed, ahead, |_| {});
                let hit = lasso_hits(&events);
                let missed = events
                    .iter()
                    .any(|e| matches!(e, Event::LassoMissed { .. }));
                assert!(hit != missed, "one or the other");
                assert!(sim.entities.is_empty(), "the lasso is gone");
                hit
            })
            .count();
        hits as f32 / 300.0
    };
    // 99% at 5 m, 80% at 149.9 m.
    let (near, far) = (rate(5.0), rate(149.9));
    assert!(near > 0.95, "{near}");
    assert!((0.72..0.88).contains(&far), "{far}");
    // A hit scores like a kick.
    let (sim, events) = (0..20)
        .map(|seed| lasso_at(seed, 5.0, |_| {}))
        .find(|(_, e)| lasso_hits(e))
        .unwrap();
    assert!(sim.riders[0].streak >= UNSEAT_POINTS);
    assert!(events.contains(&Event::SpellCast {
        rider: sim.riders[0].id,
        spell: Spell::Lasso
    }));
}

#[test]
fn a_lasso_catches_a_rider_at_full_range_who_rides_as_fast_as_they_can() {
    let caught = (0..20)
        .filter(|&seed| {
            let mut sim = straight_sim();
            sim.seed = seed;
            pair(&mut sim, (100.0, 0.0), (249.0, 1.0));
            sim.riders[0].held = Some(Spell::Lasso);
            sim.riders[1].set_pace(GALLOP_SPEED * (1.0 + WIND_BOOST));
            sim.riders[1].wind = WIND_TIME;
            let gallop = Input::default();
            let mut events = sim.step(&[with(Input::MAGIC, 0), gallop]);
            for _ in 0..(LASSO_TTL * 20.0) as usize {
                events.extend(sim.step(&[trot(), gallop]));
            }
            lasso_hits(&events)
        })
        .count();
    // 80% of them: it gets there before it is spent.
    assert!((12..20).contains(&caught), "{caught} of 20");
}

#[test]
fn a_lasso_with_nobody_ahead_in_range_flies_on_and_catches_nothing() {
    // Rider 1 out of range ahead, then behind.
    for ahead in [155.0, -10.0] {
        let mut sim = straight_sim();
        pair(&mut sim, (100.0, 0.0), (100.0 + ahead, 1.0));
        sim.riders[0].held = Some(Spell::Lasso);
        let events = cast(&mut sim);
        assert_eq!(sim.riders[0].held, None, "cast all the same");
        assert!(events.contains(&Event::SpellCast {
            rider: sim.riders[0].id,
            spell: Spell::Lasso
        }));
        assert_eq!(sim.entities.len(), 1, "flying");
        // As far as a lasso reaches, not farther.
        let mut reached = 0.0;
        let mut events = Vec::new();
        for _ in 0..60 {
            events.extend(trot_for(&mut sim, 1));
            for e in &sim.entities {
                reached = e.s - 100.0;
            }
        }
        assert!((140.0..=151.0).contains(&reached), "{reached}");
        assert!(sim.entities.is_empty(), "spent");
        assert!(!lasso_hits(&events));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::LassoMissed { .. })),
            "nobody to miss"
        );
        assert!(sim.riders[1].is_mounted());
    }
}

#[test]
fn a_shield_stops_a_lasso_and_a_jump_dodges_it() {
    // Seed 0 rolls a hit at 5 m (checked without a shield first).
    assert!(lasso_hits(&lasso_at(0, 5.0, |_| {}).1));
    let (sim, events) = lasso_at(0, 5.0, |sim| sim.riders[1].shield = SHIELD_TIME);
    assert!(!lasso_hits(&events));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::ShieldBlocked { .. }))
    );
    assert!(sim.riders[1].is_mounted());
    // Jumping as it is fired: in the air when it gets there.
    let (sim, events) = lasso_with(0, 5.0, |_| {}, with(Input::JUMP, 0));
    assert!(!lasso_hits(&events));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::LassoMissed { .. }))
    );
    assert!(sim.riders[1].is_mounted());
}

#[test]
fn knocking_someone_off_with_a_kick_gives_a_boost_twice_as_strong_with_thunder() {
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
    sim.step(&[with(Input::KICK, 0), trot()]);
    assert!(!sim.riders[1].is_mounted());
    assert_eq!(sim.riders[0].boost_power, KICK_BOOST);
    assert!((sim.riders[0].boost - KICK_BOOST_TIME).abs() < 0.1);
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
    sim.riders[0].held = Some(Spell::Thunder);
    cast(&mut sim);
    sim.step(&[with(Input::KICK, 0), trot()]);
    assert!(!sim.riders[1].is_mounted());
    assert_eq!(sim.riders[0].boost_power, 2.0 * KICK_BOOST);
    // A miss gives nothing.
    let mut sim = straight_sim();
    pair(&mut sim, (100.0, 0.0), (110.0, 1.5));
    sim.step(&[with(Input::KICK, 0), trot()]);
    assert_eq!(sim.riders[0].boost, 0.0);
}

#[test]
fn a_shield_blocks_one_kick_then_pops() {
    let mut sim = straight_sim();
    let (a, b) = pair(&mut sim, (100.0, 0.0), (100.0, 1.6));
    sim.riders[1].shield = SHIELD_TIME;
    let events = kick_and_wait(&mut sim);
    assert!(events.contains(&Event::ShieldBlocked { rider: b, by: a }));
    assert!(!was_hit(&events));
    assert!(sim.riders[1].is_mounted() && sim.riders[1].shield == 0.0);
    // No points for a blocked kick; the next one lands.
    assert_eq!(sim.riders[0].unseats, 0);
    let events = kick_and_wait(&mut sim);
    assert!(unseated(&events, a, b, UnseatHow::Kick));
}

#[test]
fn a_shield_blocks_a_landing() {
    // The setup of `landing_on_a_rider_unseats_them`, with a shield.
    let mut sim = straight_sim();
    let (a, b) = pair(&mut sim, (94.0, 0.0), (100.0, 0.3));
    pace(&mut sim, 0, GALLOP_SPEED);
    pace(&mut sim, 1, CANTER_SPEED);
    sim.riders[1].shield = SHIELD_TIME;
    let jump = Input {
        buttons: Input::JUMP,
        ..trot()
    };
    let canter = trot();
    let mut events = sim.step(&[jump, canter]);
    for _ in 0..15 {
        events.extend(sim.step(&[Input { buttons: 0, ..jump }, canter]));
    }
    assert!(events.contains(&Event::ShieldBlocked { rider: b, by: a }));
    assert!(!unseated(&events, a, b, UnseatHow::Landing));
    assert!(sim.riders[1].is_mounted());
}

#[test]
fn thunder_kick_reaches_twice_as_far_sideways_and_breaks_shields() {
    // Out of a normal kick's reach.
    let mut sim = straight_sim();
    let (_, b) = pair(&mut sim, (100.0, 0.0), (100.0, 4.0));
    kick_and_wait(&mut sim);
    assert!(sim.rider(b).unwrap().is_mounted());
    // A Thunder Kick reaches no further ahead: still beside only.
    let mut sim = straight_sim();
    let (_, b) = pair(&mut sim, (100.0, 0.0), (102.0, 4.0));
    sim.riders[0].held = Some(Spell::Thunder);
    cast(&mut sim);
    kick_and_wait(&mut sim);
    assert!(sim.rider(b).unwrap().is_mounted());
    // Beside, far out, with a Thunder Kick, through a shield.
    let mut sim = straight_sim();
    let (a, b) = pair(&mut sim, (100.0, 0.0), (99.0, 4.0));
    sim.riders[0].held = Some(Spell::Thunder);
    sim.riders[1].shield = SHIELD_TIME;
    assert!(cast(&mut sim).contains(&Event::SpellCast {
        rider: a,
        spell: Spell::Thunder
    }));
    assert_eq!(sim.kick_aim(0, 0.0), 1.0);
    let events = kick_and_wait(&mut sim);
    assert!(events.contains(&Event::ShieldBroken { rider: b, by: a }));
    assert!(unseated(&events, a, b, UnseatHow::Kick));
    assert!(!sim.riders[0].thunder && sim.riders[0].effects() == 0);
}

#[test]
fn a_thunder_kick_keeps_the_victim_down_longer() {
    let down_for = |thunder: bool| {
        let mut sim = straight_sim();
        let (_, b) = pair(&mut sim, (100.0, 0.0), (100.0, 1.5));
        if thunder {
            sim.riders[0].held = Some(Spell::Thunder);
            cast(&mut sim);
        }
        kick_and_wait(&mut sim);
        assert!(!sim.rider(b).unwrap().is_mounted());
        let mut ticks = 0;
        while !sim.rider(b).unwrap().is_mounted() {
            sim.step(&[trot(), Input::default()]);
            ticks += 1;
            assert!(ticks < 200, "never got back on");
        }
        ticks as f32 * sim.dt
    };
    let (normal, thunder) = (down_for(false), down_for(true));
    assert!(
        thunder >= normal + (THUNDER_FALL_STUN - FALL_STUN) - 0.2,
        "normal {normal} s, thunder {thunder} s"
    );
}

#[test]
fn a_vine_trips_only_the_first_rider_over_it() {
    let mut sim = straight_sim();
    // Caster ahead, two riders behind in the same line.
    let ids = riders(&mut sim, &[(100.0, 0.0), (90.0, 0.3), (84.0, -0.3)]);
    sim.riders[0].held = Some(Spell::Vine);
    cast(&mut sim);
    assert_eq!(sim.entities.len(), 1);
    let vine = sim.entities[0];
    assert_eq!((vine.kind, vine.owner), (EntityKind::Vine, ids[0]));
    assert!((vine.s - (100.0 + (TROT_SPEED * sim.dt - VINE_DROP_BEHIND) as f64)).abs() < 0.01);
    let events = trot_for(&mut sim, 40);
    let stumbles: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, Event::Stumbled { .. }))
        .collect();
    assert_eq!(
        stumbles,
        vec![&Event::Stumbled {
            rider: ids[1],
            by: ids[0]
        }]
    );
    assert!(sim.entities.is_empty());
    assert!(sim.riders[1].is_mounted());
}

#[test]
fn jumping_or_a_shield_gets_past_a_vine() {
    // Jumping over it.
    let mut sim = straight_sim();
    // The vine lands near 98.4 m; the jump carries the rider from about
    // 96 m to about 100.7 m, clear past it.
    let ids = riders(&mut sim, &[(100.0, 0.0), (95.5, 0.0)]);
    sim.riders[0].held = Some(Spell::Vine);
    cast(&mut sim);
    let mut inputs = vec![trot(), with(Input::JUMP, 0)];
    sim.step(&inputs);
    inputs[1] = trot();
    let events: Vec<Event> = (0..12).flat_map(|_| sim.step(&inputs)).collect();
    assert!(!events.iter().any(|e| matches!(e, Event::Stumbled { .. })));
    assert_eq!(sim.entities.len(), 1, "the vine is still there");
    // A shield takes it instead.
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (94.0, 0.0)]);
    sim.riders[0].held = Some(Spell::Vine);
    sim.riders[1].shield = SHIELD_TIME;
    cast(&mut sim);
    let events = trot_for(&mut sim, 30);
    assert!(events.contains(&Event::ShieldBlocked {
        rider: ids[1],
        by: ids[0]
    }));
    assert_eq!(sim.riders[1].stumble, 0.0);
    assert!(sim.entities.is_empty());
}

#[test]
fn a_vine_withers_after_its_time() {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0)]);
    sim.riders[0].held = Some(Spell::Vine);
    cast(&mut sim);
    trot_for(&mut sim, (VINE_TIME * 20.0) as usize - 2);
    assert_eq!(sim.entities.len(), 1);
    trot_for(&mut sim, 4);
    assert!(sim.entities.is_empty());
}

// ---- Obstacles and cliffs ---------------------------------------------------

/// Slips of one rider through long mud, held at `speed`.
fn slips(seed: u64, speed: f32) -> Vec<u64> {
    let world = straight_sim()
        .world
        .with_obstacles(vec![Obstacle::mud(50.0, 1900.0, -7.0, 7.0)]);
    let mut sim = Sim::new(world, seed, 20);
    sim.add_rider_at(60.0, 0.0);
    pace(&mut sim, 0, speed);
    let input = trot();
    let mut at = Vec::new();
    for _ in 0..20 * 60 {
        for e in sim.step(&[input]) {
            if matches!(e, Event::Slipped { .. }) {
                at.push(sim.tick);
            }
        }
    }
    at
}

#[test]
fn full_speed_in_mud_slips_now_and_then_the_same_way_every_time() {
    let galloping = slips(3, GALLOP_SPEED);
    // Stumbles slow the rider, so fewer than 0.25/s over the minute.
    assert!((4..=15).contains(&galloping.len()), "{galloping:?}");
    assert_eq!(slips(3, GALLOP_SPEED), galloping);
    assert_ne!(slips(4, GALLOP_SPEED), galloping);
    // Braking to a canter keeps you below slipping speed in the mud.
    assert!(slips(3, CANTER_SPEED).is_empty());
}

#[test]
fn flying_off_a_cliff_onto_a_rider_unseats_them() {
    let world = straight_sim().world.with_cliff(40, 6.0); // lip at 200 m
    let mut sim = Sim::new(world, 1, 20);
    // Both cantering, the victim ahead and already on the ramp, a slower horse.
    let a = sim.add_rider_at(199.6, 0.0);
    let b = sim.add_rider_at(203.1, 0.3);
    pace(&mut sim, 0, CANTER_SPEED + 2.5);
    pace(&mut sim, 1, CANTER_SPEED);
    let canter = trot();
    let events: Vec<Event> = (0..40).flat_map(|_| sim.step(&[canter, canter])).collect();
    assert!(events.contains(&Event::Launched { rider: a }));
    assert!(!events.contains(&Event::Launched { rider: b }));
    assert!(unseated(&events, a, b, UnseatHow::Landing), "{events:?}");
}

#[test]
fn rocks_and_landings_are_reported() {
    let world = straight_sim()
        .world
        .with_obstacles(vec![Obstacle::rock(100.0, 0.0)]);
    let mut sim = Sim::new(world, 1, 20);
    let id = sim.add_rider_at(95.0, 0.0);
    pace(&mut sim, 0, CANTER_SPEED);
    let canter = trot();
    let events: Vec<Event> = (0..20).flat_map(|_| sim.step(&[canter])).collect();
    assert!(events.contains(&Event::HitRock {
        rider: id,
        thrown: true
    }));
}

fn hazard_sim(hazards: crate::hazards::Hazards) -> Sim {
    let world = World::from_segments(vec![
        Segment {
            curve: 0.0,
            height: 0.0
        };
        400
    ])
    .with_hazards(hazards);
    Sim::new(world, 1, 20)
}

fn site(kind: HazardKind, s: f64) -> crate::hazards::Hazards {
    crate::hazards::Hazards {
        sites: vec![crate::hazards::HazardSite {
            id: 7,
            kind,
            s,
            side: 1.0,
            trigger: 60.0,
        }],
        ..Default::default()
    }
}

fn hazard_hits(events: &[Event]) -> Vec<(u32, bool)> {
    events
        .iter()
        .filter_map(|e| match *e {
            Event::HazardHit { rider, thrown, .. } => Some((rider, thrown)),
            _ => None,
        })
        .collect()
}

/// No input: riders stand still once `pace_all(sim, 0.0)` holds them.
fn stand() -> Input {
    Input::default()
}

#[test]
fn a_tree_falls_as_riders_come_near_and_crushes_whoever_is_under_it() {
    let mut sim = hazard_sim(site(HazardKind::Tree, 300.0));
    // a stands well short of the trigger distance: nothing happens.
    let a = riders(&mut sim, &[(200.0, 0.0)])[0];
    pace(&mut sim, 0, 0.0);
    for _ in 0..20 {
        sim.step(&[stand()]);
    }
    assert!(sim.entities.is_empty());
    // b comes within 60 m; c stands under the tree's fall, d beside it
    // (the tree reaches from its root at the right edge 10 m across).
    let ids = riders(&mut sim, &[(245.0, 0.0), (300.0, 3.0), (300.0, -3.0)]);
    pace_all(&mut sim, 0.0);
    let mut events = Vec::new();
    for _ in 0..((HAZARD_FALL_TIME + 0.2) * 20.0) as usize {
        events.extend(sim.step(&[stand(); 4]));
    }
    let trees: Vec<_> = sim
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Tree)
        .collect();
    assert_eq!(trees.len(), 1);
    assert_eq!(hazard_phase(trees[0]), HazardPhase::Down);
    assert_eq!(hazard_hits(&events), vec![(ids[1], true)]);
    assert!(!sim.riders[2].is_mounted());
    for id in [a, ids[0], ids[2]] {
        assert!(sim.riders[sim.index_of(id).unwrap()].is_mounted());
    }
    // It doesn't fall again while it lies there and its site re-arms.
    sim.riders[1].s = 280.0;
    for _ in 0..20 * 20 {
        sim.step(&[stand(); 4]);
    }
    assert_eq!(
        sim.entities
            .iter()
            .filter(|e| e.kind == EntityKind::Tree)
            .count(),
        1
    );
}

fn herd(s: f64, side: f32, wide: bool) -> crate::hazards::Hazards {
    crate::hazards::Hazards {
        stampedes: vec![crate::hazards::Stampede {
            id: 9,
            s,
            side,
            wide,
            trigger: 160.0,
        }],
        ..Default::default()
    }
}

#[test]
fn a_herd_charges_at_riders_and_throws_off_whoever_is_in_its_path_even_jumping() {
    let mut sim = hazard_sim(herd(1000.0, 1.0, true));
    // Out of reach: it grazes on.
    riders(&mut sim, &[(800.0, 0.0)]);
    pace(&mut sim, 0, 0.0);
    sim.step(&[stand()]);
    assert!(sim.entities.is_empty());
    // Within 160 m: it charges down the road on the right two thirds.
    // a stands in its path, b jumps as it comes, c keeps to the free third.
    sim.riders[0].s = 850.0;
    let ids = riders(&mut sim, &[(900.0, 3.0), (900.0, -5.0)]);
    pace_all(&mut sim, 0.0);
    let mut events = sim.step(&[stand(); 3]);
    let e = sim.entities[0];
    assert_eq!(
        (e.kind, stampede_phase(&e)),
        (EntityKind::Stampede, StampedePhase::Running)
    );
    let (lo, hi) = crate::hazards::stampede_band(e.x);
    assert!(
        lo < 3.0 && hi > ROAD_HALF_WIDTH && -5.0 < lo - 2.0,
        "{lo}..{hi}"
    );
    let mut jumped = false;
    for _ in 0..20 * 17 {
        let front = sim.entities[0].s;
        let jump = !jumped && front - sim.riders[0].s < 6.0;
        jumped |= jump;
        let a = if jump { with(Input::JUMP, 0) } else { stand() };
        events.extend(sim.step(&[a, stand(), stand()]));
    }
    assert!(jumped);
    let hits: Vec<u32> = hazard_hits(&events).into_iter().map(|(id, _)| id).collect();
    assert_eq!(hits, vec![ids[0], sim.riders[0].id]);
    assert!(events.iter().all(|e| !matches!(
        e,
        Event::HazardHit { hazard, thrown: false, .. } if *hazard == HazardKind::Stampede
    )));
    assert!(sim.riders[2].is_mounted());
}

#[test]
fn a_herd_never_sets_off_on_top_of_a_rider() {
    let mut sim = hazard_sim(herd(1000.0, 1.0, true));
    // b is in range, but a is too close to react: it waits.
    riders(&mut sim, &[(1000.0 - 20.0, 0.0), (900.0, 0.0)]);
    pace_all(&mut sim, 0.0);
    sim.step(&[stand(); 2]);
    assert!(sim.entities.is_empty());
    // a just went past its spot, where the herd would appear: it still waits.
    sim.riders[0].s = 1000.0 + 10.0;
    sim.step(&[stand(); 2]);
    assert!(sim.entities.is_empty());
    // a is well past (or far enough before): it charges.
    sim.riders[0].s = 1000.0 + STAMPEDE_DEPTH as f64 + 5.0;
    sim.step(&[stand(); 2]);
    assert_eq!(sim.entities.len(), 1);
    assert!(sim.riders.iter().all(|r| r.is_mounted()));
}

#[test]
fn a_herd_runs_its_course_leaves_the_road_and_comes_back_later() {
    let mut sim = hazard_sim(herd(1000.0, -1.0, false));
    riders(&mut sim, &[(900.0, 0.0)]);
    pace(&mut sim, 0, 0.0);
    sim.riders[0].x = 5.0; // out of its way: the left half
    sim.step(&[stand()]);
    let ticks = |secs: f32| (secs * 20.0).round() as usize;
    for _ in 0..ticks(STAMPEDE_RUN_TIME) {
        sim.step(&[stand()]);
    }
    let e = sim.entities[0];
    assert_eq!(stampede_phase(&e), StampedePhase::Leaving);
    let ran = 1000.0 - e.s;
    assert!(
        (ran - (STAMPEDE_SPEED * STAMPEDE_RUN_TIME) as f64).abs() < 1.0,
        "{ran}"
    );
    assert!(sim.riders[0].is_mounted());
    // Gone, and no new herd while the spot re-arms though a rider is near.
    for _ in 0..ticks(STAMPEDE_LEAVE_TIME + 1.0) {
        sim.step(&[stand()]);
    }
    assert_eq!(sim.entities.len(), 1);
    assert_eq!(stampede_phase(&sim.entities[0]), StampedePhase::Gone);
    for _ in 0..ticks(STAMPEDE_REARM_TIME) {
        sim.step(&[stand()]);
    }
    // Re-armed: it charges again.
    assert_eq!(sim.entities.len(), 1);
    assert_eq!(stampede_phase(&sim.entities[0]), StampedePhase::Running);
}

#[test]
fn nobody_gets_a_fresh_horse_in_the_path_of_a_herd() {
    let mut sim = hazard_sim(herd(1000.0, 1.0, true));
    riders(&mut sim, &[(900.0, -5.0)]);
    sim.step(&[stand()]);
    let (lo, _) = crate::hazards::stampede_band(sim.entities[0].x);
    let (_, x) = sim.clear_spot(950.0, 4.0);
    assert!(x < lo - 0.5, "{x}");
    // Behind its back it's fine.
    let (_, x) = sim.clear_spot(1100.0, 4.0);
    assert_eq!(x, 4.0);
}

#[test]
fn a_fallen_tree_throws_the_fast_trips_the_slow_and_is_jumped() {
    let mut sim = hazard_sim(Default::default());
    sim.entities.push(Entity {
        id: 7,
        kind: EntityKind::Tree,
        s: 300.0,
        x: ROAD_EDGE + TREE_ROOT_OUT,
        ttl: HAZARD_REARM_TIME + HAZARD_DOWN_TIME * 0.5,
        owner: 0,
    });
    let ids = riders(
        &mut sim,
        &[(290.0, 2.0), (298.0, 4.0), (297.0, 6.0), (290.0, -3.0)],
    );
    sim.riders[0].speed = GALLOP_SPEED;
    sim.riders[2].speed = GALLOP_SPEED;
    sim.riders[3].speed = GALLOP_SPEED;
    let gallop = Input::default();
    let mut events = Vec::new();
    for t in 0..20 {
        let jump = Input {
            buttons: if t == 0 { Input::JUMP } else { 0 },
            ..gallop
        };
        events.extend(sim.step(&[gallop, trot(), jump, gallop]));
    }
    let mut hits = hazard_hits(&events);
    hits.sort();
    assert_eq!(hits, vec![(ids[0], true), (ids[1], false)]);
    assert!(
        sim.riders[2].is_mounted() && sim.riders[2].s > 305.0,
        "jumped over"
    );
    assert!(sim.riders[3].is_mounted(), "rode past the tip");
}

#[test]
fn a_rockfall_drops_a_few_boulders_and_leaves_a_line_free() {
    for seed in 0..20 {
        let mut sim = hazard_sim(site(HazardKind::Rockfall, 300.0));
        sim.seed = seed;
        riders(&mut sim, &[(250.0, 0.0)]);
        pace(&mut sim, 0, 0.0);
        sim.step(&[stand()]);
        let mut spans: Vec<(f32, f32)> = sim
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Boulder)
            .map(|e| {
                assert!((300.0..=300.0 + ROCKFALL_SPREAD as f64).contains(&e.s));
                let (lo, hi, _) = hazard_extent(e);
                (lo, hi)
            })
            .collect();
        assert!(
            (ROCKFALL_MIN..=ROCKFALL_MAX).contains(&spans.len()),
            "seed {seed}"
        );
        assert!(widest_gap(&mut spans) >= CLEAR_LINE, "seed {seed}");
        // The boulders are cleared away after lying on the road.
        for _ in 0..((HAZARD_FALL_TIME + HAZARD_DOWN_TIME) * 20.0) as usize + 1 {
            sim.step(&[stand()]);
        }
        assert!(sim.entities.is_empty());
    }
}

#[test]
fn a_broken_bridge_drops_riders_off_the_beam_unless_they_jump() {
    let mut sim = hazard_sim(crate::hazards::Hazards {
        bridges: vec![crate::hazards::Bridge {
            s: 300.0,
            length: 7.0,
            beam_min: 0.0,
            beam_max: BEAM_WIDTH,
        }],
        ..Default::default()
    });
    let ids = riders(&mut sim, &[(280.0, -3.0), (280.0, 0.7), (280.0, -5.0)]);
    pace_all(&mut sim, GALLOP_SPEED);
    let gallop = Input::default();
    let mut events = Vec::new();
    let mut back_on = None;
    for t in 0..20 * 4 {
        // c jumps 4 m before the hole (0.6 s at 22 m/s carries 13 m).
        let jump = Input {
            buttons: if sim.riders[2].s >= 296.0 && sim.riders[2].s < 297.2 {
                Input::JUMP
            } else {
                0
            },
            ..gallop
        };
        events.extend(sim.step(&[gallop, gallop, jump]));
        let fell = events.contains(&Event::FellInGap { rider: ids[0] });
        if back_on.is_none() && fell && sim.riders[0].is_mounted() {
            back_on = Some(t);
        }
    }
    let fell: Vec<_> = events
        .iter()
        .filter_map(|e| match *e {
            Event::FellInGap { rider } => Some(rider),
            _ => None,
        })
        .collect();
    assert_eq!(fell, vec![ids[0]]);
    assert!(sim.riders[1].is_mounted() && sim.riders[2].is_mounted());
    assert!(sim.riders[1].s > 310.0 && sim.riders[2].s > 310.0);
    // A fresh horse after about GAP_RESPAWN_DELAY, not the usual wait.
    assert!(back_on.is_some(), "respawned");
}

#[test]
fn rain_makes_bends_push_harder() {
    let drift = |rain: bool| {
        let world = World::from_segments(vec![
            Segment {
                curve: 1.0 / 200.0,
                height: 0.0
            };
            400
        ])
        .with_hazards(crate::hazards::Hazards {
            rain: if rain {
                vec![crate::hazards::Rain {
                    s: 0.0,
                    length: 1000.0,
                }]
            } else {
                vec![]
            },
            ..Default::default()
        });
        let mut sim = Sim::new(world, 1, 20);
        riders(&mut sim, &[(100.0, 0.0)]);
        pace(&mut sim, 0, CANTER_SPEED);
        let canter = trot();
        for _ in 0..20 {
            sim.step(&[canter]);
        }
        sim.riders[0].x
    };
    let (dry, wet) = (drift(false), drift(true));
    assert!(dry < 0.0, "pushed outward (left on a right bend): {dry}");
    assert!(wet < dry * 1.15, "dry {dry}, wet {wet}");
}

/// Random riders for comparing lookups: bunched and spread out, some on the
/// same spot, some thrown off (their horse elsewhere) or in the air, far down
/// the road.
fn random_roster(seed: u64) -> Sim {
    let mut rng = crate::rng::Rng::new(seed);
    let mut sim = straight_sim();
    let n = rng.range_usize(1, 60);
    let base = 3_000_000.0 + rng.range(0.0, 1000.0) as f64;
    for k in 0..n {
        let s = match rng.range_usize(0, 4) {
            0 => base + rng.range(0.0, 20.0) as f64,
            1 => base + rng.range(-400.0, 400.0) as f64,
            2 if k > 0 => sim.riders[rng.range_usize(0, k - 1)].s,
            _ => base + rng.range(-50_000.0, 50_000.0) as f64,
        };
        sim.add_rider_at(s, rng.range(-ROAD_EDGE, ROAD_EDGE));
        let r = sim.riders.last_mut().unwrap();
        r.streak = rng.range_usize(0, 4) as f64;
        if rng.chance(0.15) {
            r.knock_off();
            r.horse_s = r.s + rng.range(-300.0, 300.0) as f64;
        } else if rng.chance(0.1) {
            r.airborne = true;
        }
    }
    sim
}

/// M27 B: gaps, pull, slipstream and standings from riders in road order
/// are exactly what looking at every pair gives (the code before M27 B).
#[test]
fn lookups_in_road_order_match_looking_at_every_pair() {
    fn gaps(sim: &Sim, i: usize) -> (Option<f32>, Option<f32>) {
        let me = &sim.riders[i];
        let (mut ahead, mut behind): (Option<f32>, Option<f32>) = (None, None);
        for (j, o) in sim.riders.iter().enumerate() {
            if j == i {
                continue;
            }
            let d = signed_delta(me.s, o.s);
            if d >= 0.0 {
                ahead = Some(ahead.map_or(d, |a| a.min(d)));
            } else {
                behind = Some(behind.map_or(-d, |b| b.min(-d)));
            }
        }
        (ahead, behind)
    }
    fn wake(sim: &Sim, i: usize) -> u8 {
        let me = &sim.riders[i];
        if !me.is_grounded_rider() {
            return 0;
        }
        let mut best = 0.0f32;
        for (j, o) in sim.riders.iter().enumerate() {
            if j == i || !o.is_grounded_rider() {
                continue;
            }
            let ds = signed_delta(me.s, o.s);
            let dx = (o.x - me.x).abs();
            let along = if ds <= WAKE_NEAR || ds >= WAKE_MAX {
                0.0
            } else if ds < WAKE_FULL_FROM {
                (ds - WAKE_NEAR) / (WAKE_FULL_FROM - WAKE_NEAR)
            } else if ds <= WAKE_FULL_TO {
                1.0
            } else {
                (WAKE_MAX - ds) / (WAKE_MAX - WAKE_FULL_TO)
            };
            let side = if dx <= WAKE_CORE {
                1.0
            } else if dx >= WAKE_HALF_WIDTH {
                0.0
            } else {
                (WAKE_HALF_WIDTH - dx) / (WAKE_HALF_WIDTH - WAKE_CORE)
            };
            best = best.max(along * side);
        }
        (best * 255.0).round() as u8
    }
    fn standings(riders: &[Rider], i: usize) -> crate::standings::Standings {
        use crate::standings::{STANDINGS_EACH_WAY, StandingLine, Standings};
        let line = |r: &Rider, ds: f32| StandingLine {
            id: r.id,
            progress_km: (r.odometer / 1000.0) as f32,
            ds,
            mounted: r.is_mounted(),
        };
        let me = &riders[i];
        let mut ahead = Vec::new();
        let mut behind = Vec::new();
        for (k, o) in riders.iter().enumerate() {
            if k == i {
                continue;
            }
            let d = signed_delta(me.s, o.s);
            if d >= 0.0 {
                ahead.push((d, k));
            } else {
                behind.push((d, k));
            }
        }
        let lines = |mut list: Vec<(f32, usize)>| -> Vec<StandingLine> {
            list.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()).then(a.1.cmp(&b.1)));
            list.into_iter().map(|(d, k)| line(&riders[k], d)).collect()
        };
        let (mut ahead, mut behind) = (lines(ahead), lines(behind));
        let first = ahead.last().copied().unwrap_or_else(|| line(me, 0.0));
        ahead.truncate(STANDINGS_EACH_WAY);
        behind.truncate(STANDINGS_EACH_WAY);
        Standings {
            first: Some(first),
            ahead,
            behind,
        }
    }

    for seed in 0..300 {
        let sim = random_roster(seed);
        let by = sim.by_road();
        for i in 0..sim.riders.len() {
            assert_eq!(sim.gaps_by(&by, i), gaps(&sim, i), "seed {seed} rider {i}");
            assert_eq!(sim.wake_by(&by, i), wake(&sim, i), "seed {seed} rider {i}");
            assert_eq!(
                crate::standings::standings_by(&sim.riders, &by, i),
                standings(&sim.riders, i),
                "seed {seed} rider {i}"
            );
        }
    }
}

// ---- Solid horses (M42) ----

/// Rider 0 on rider 1's line at full speed, 8 m behind.
fn chase() -> Sim {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (108.0, 0.0)]);
    pace_all(&mut sim, GALLOP_SPEED);
    sim
}

fn ahead_of(sim: &Sim, i: usize, j: usize) -> f32 {
    signed_delta(sim.riders[i].s, sim.riders[j].s)
}

#[test]
fn behind_a_horse_we_follow_it_at_its_speed_and_it_goes_smoothly() {
    let mut sim = chase();
    let mut last = sim.riders[0].speed;
    for _ in 0..20 * 12 {
        let s = sim.riders[0].s;
        sim.step(&[trot(), trot()]);
        let r = &sim.riders[0];
        assert_eq!(sim.riders[1].speed, GALLOP_SPEED, "it isn't pushed");
        assert!(r.speed > GALLOP_SPEED - 0.05, "nor are we thrown back");
        assert!(ahead_of(&sim, 0, 1) > HORSE_LENGTH - 0.05, "never into it");
        assert!(r.s > s, "never moved back");
        assert!(last - r.speed <= 1.3 * HOLD_GENTLY * sim.dt, "no jerk");
        last = r.speed;
    }
    // Right behind it, at its speed, the slipstream's charge full.
    assert!(ahead_of(&sim, 0, 1) < HORSE_LENGTH + 0.1);
    assert!((sim.riders[0].speed - GALLOP_SPEED).abs() < 0.1);
    assert_eq!(sim.riders[0].tow, 1.0);
}

#[test]
fn going_around_takes_the_slingshot_past() {
    let mut sim = chase();
    for _ in 0..20 * 4 {
        sim.step(&[trot(), trot()]);
    }
    let id = sim.riders[0].id;
    let mut slung = false;
    for _ in 0..20 * 2 {
        let steer = if sim.riders[0].x < 1.8 { 127 } else { 0 };
        slung |= sim
            .step(&[with(0, steer), trot()])
            .contains(&Event::Slingshot { rider: id });
    }
    assert!(slung);
    assert!(ahead_of(&sim, 0, 1) < 0.0, "past it");
}

#[test]
fn beside_a_horse_you_neither_ride_into_it_nor_shove_it() {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, -2.0), (100.5, 0.0)]);
    pace_all(&mut sim, GALLOP_SPEED);
    let start = sim.riders[1].x;
    for _ in 0..40 {
        sim.step(&[with(0, 127), trot()]);
        assert!(sim.riders[1].x - sim.riders[0].x >= HORSE_WIDTH - 1e-3);
        assert_eq!(sim.riders[1].x, start);
        // Level all the while: steering into it costs speed (M41 C).
        let s = sim.riders[1].s - 0.5;
        sim.riders[0].s = s;
    }
    assert!(sim.riders[1].x - sim.riders[0].x < HORSE_WIDTH + 0.05);
    assert!(sim.riders[0].side_speed < 0.1, "nothing builds up");
    // Both into each other: they meet in the middle.
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, -2.0), (100.0, 2.0)]);
    pace_all(&mut sim, GALLOP_SPEED);
    for _ in 0..40 {
        sim.step(&[with(0, 127), with(0, -127)]);
        assert!(sim.riders[1].x - sim.riders[0].x >= HORSE_WIDTH - 1e-3);
    }
    assert!((sim.riders[0].x + sim.riders[1].x).abs() < 0.01);
}

#[test]
fn slow_horses_are_solid_too_fallen_and_jumping_riders_are_not() {
    let passes = |setup: &dyn Fn(&mut Sim), theirs: Input| {
        let mut sim = chase();
        setup(&mut sim);
        for _ in 0..20 * 3 {
            sim.step(&[trot(), theirs]);
        }
        ahead_of(&sim, 0, 1) < 0.0
    };
    assert!(!passes(&|_| {}, trot()));
    assert!(!passes(&|sim| pace(sim, 1, 5.0), trot()));
    assert!(!passes(&|sim| pace(sim, 1, 0.0), trot()));
    assert!(passes(&|sim| sim.riders[1].knock_off(), trot()));
    // In the air we ride on over them.
    let mut sim = chase();
    pace(&mut sim, 1, 13.0);
    let clear = sim.riders[0].s + 5.6;
    sim.riders[1].s = clear;
    sim.step(&[with(Input::JUMP, 0), trot()]);
    let speed = sim.riders[0].speed;
    for _ in 0..12 {
        sim.step(&[trot(), trot()]);
    }
    assert!(ahead_of(&sim, 0, 1) < 0.0 && sim.riders[0].speed <= speed);
}

#[test]
fn whoever_lands_in_another_horse_is_soon_clear_of_it() {
    let mut sim = straight_sim();
    riders(&mut sim, &[(100.0, 0.0), (101.5, 0.2)]);
    pace_all(&mut sim, GALLOP_SPEED);
    let mut ticks = 0;
    while ahead_of(&sim, 0, 1) < HORSE_LENGTH - 0.1 {
        sim.step(&[trot(), trot()]);
        ticks += 1;
        assert!(ticks < 20, "within a second");
    }
    assert_eq!(sim.riders[1].speed, GALLOP_SPEED, "the one ahead rides on");
}

/// How many times a rider got from behind another horse to before it without
/// going around or over it, in 2.5 minutes of bots on `seed`; and the share
/// of the riding time spent well inside another horse.
fn ridden_through(seed: u64) -> (u32, f32) {
    let mut sim = Sim::new(World::generate(seed), seed, 20);
    for k in 0..12 {
        sim.add_rider_at(10.0 + k as f64 * 4.0, (k % 4) as f32 * 2.5 - 3.75);
    }
    let mut bots: Vec<_> = (0..12).map(crate::bot::Bot::new).collect();
    // Pairs in one line, by who is ahead, from when there was room between them.
    let mut lined_up = BTreeMap::new();
    let (mut through, mut inside, mut ridden) = (0, 0, 0);
    for _ in 0..20 * 150 {
        let inputs: Vec<Input> = (bots.iter_mut().enumerate())
            .map(|(i, b)| b.think(&sim, i))
            .collect();
        sim.step(&inputs);
        for i in 0..12 {
            ridden += u32::from(sim.riders[i].is_grounded_rider());
            for j in i + 1..12 {
                let (a, b) = (&sim.riders[i], &sim.riders[j]);
                let ds = signed_delta(a.s, b.s);
                if !a.is_grounded_rider() || !b.is_grounded_rider() || (b.x - a.x).abs() >= IN_LINE
                {
                    lined_up.remove(&(i, j));
                } else if ds.abs() >= BESIDE_LENGTH {
                    let was = lined_up.insert((i, j), ds > 0.0);
                    through += u32::from(was.is_some_and(|ahead| ahead != (ds > 0.0)));
                } else {
                    inside += 2;
                }
            }
        }
    }
    (through, inside as f32 / ridden as f32)
}

#[test]
fn a_pack_of_bots_never_rides_through_one_another() {
    // Before M42 13 to 20 times in 5 minutes of each road, 4 to 9 % of the time.
    let roads: Vec<(u32, f32)> = std::thread::scope(|scope| {
        let roads: Vec<_> = (1..=4)
            .map(|seed| scope.spawn(move || ridden_through(seed)))
            .collect();
        roads.into_iter().map(|r| r.join().unwrap()).collect()
    });
    println!("{roads:?}");
    assert!(roads.iter().all(|r| r.0 == 0), "{roads:?}");
    assert!(roads.iter().all(|r| r.1 < 0.01), "{roads:?}");
}

/// How often bots rode straight through a player among 11 of them who brakes
/// (stopping now and then), falls and sets off again, in 100 s of `seed`'s
/// road: through their horse, and over them on foot.
fn ridden_through_a_player(seed: u64) -> (u32, u32) {
    let mut sim = Sim::new(World::generate(seed), seed, 20);
    for k in 0..12 {
        sim.add_rider_at(10.0 + k as f64 * 4.0, (k % 4) as f32 * 2.5 - 3.75);
    }
    let mut bots: Vec<_> = (0..12).map(crate::bot::Bot::new).collect();
    let mut behind = [false; 12];
    let (mut through, mut over) = (0, 0);
    for t in 0..20 * 100 {
        let mut inputs: Vec<Input> = (bots.iter_mut().enumerate())
            .map(|(i, b)| b.think(&sim, i))
            .collect();
        let me = &sim.riders[0];
        let pace = [25.0, 15.0, 8.0, 0.0][t / 80 % 4];
        inputs[0].buttons = if me.speed > pace { Input::BRAKE } else { 0 };
        if t % 400 == 399 && me.is_grounded_rider() {
            sim.riders[0].trip();
        }
        // Those who are gone come up from behind again.
        let s = sim.riders[0].s;
        for k in 1..12 {
            let o = &mut sim.riders[k];
            if t % 160 == 0 && o.is_mounted() && signed_delta(s, o.s) > 30.0 {
                o.s = s - 20.0 - k as f64 * 5.0;
                behind[k] = false;
            }
        }
        sim.step(&inputs);
        let me = &sim.riders[0];
        for k in 1..12 {
            let o = &sim.riders[k];
            let ds = signed_delta(o.s, me.s);
            if !o.is_grounded_rider() || me.airborne || (o.x - me.x).abs() >= IN_LINE {
                behind[k] = false;
            } else if ds >= BESIDE_LENGTH {
                behind[k] = true;
            } else if ds <= -BESIDE_LENGTH && std::mem::take(&mut behind[k]) {
                *(if me.is_mounted() {
                    &mut through
                } else {
                    &mut over
                }) += 1;
            }
        }
    }
    (through, over)
}

#[test]
fn bots_go_around_a_player_who_brakes_falls_and_sets_off() {
    let roads: Vec<(u32, u32)> = (1..=6).map(ridden_through_a_player).collect();
    println!("{roads:?}");
    assert_eq!(roads.iter().map(|r| r.0).sum::<u32>(), 0, "{roads:?}");
    // (On foot now and then a weak one that isn't looking.)
    assert!(roads.iter().map(|r| r.1).sum::<u32>() <= 6, "{roads:?}");
}
