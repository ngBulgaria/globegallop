//! Horses that ride by code of their own (M31 A) in a featured race: what each
//! is shown every tick, the answer it gives, and what happens when its code
//! crashes. The code itself knows only the [`View`] (`horse-code/api`), never
//! the [`Sim`]: not the seed, nor the road beyond its sight, nor who among
//! the riders is a person.
//!
//! What the other riders do, hazards going off and orbs being taken reach
//! the code [`HORSE_REACTION`] ticks late, as they would a person. It is shown
//! them where they would be by now had they gone on as they did then, so
//! only what is new comes late.
//!
//! The answers go into the race as a person's presses do
//! ([`Ride::step`]), and are recorded the same way, so a race can be ridden
//! again without the code.

use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};

use gallop_horse_api as api;
use gallop_horse_api::{Answer, Code, List, Memory, View};

use crate::magic::{Entity, EntityKind, Orb, Spell};
use crate::obstacles::ObstacleKind;
use crate::race::RaceView;
use crate::ride::Ride;
use crate::rider::{Input, Rider};
use crate::rng::Rng;
use crate::sim::{HazardPhase, Sim, StampedePhase};
use crate::sim::{hazard_extent, hazard_phase, stampede_extent, stampede_phase};
use crate::tuning::*;
use crate::world::{SEGMENT_LENGTH, signed_delta};

/// Hazards are shown until they are this far behind.
const HAZARDS_BEHIND: f32 = 20.0;
/// Mixed into the seed for the numbers riders go by, and for the dice.
const WHO_SALT: u64 = 0x3B1D_C0DE_0A11;
const DICE_SALT: u64 = 0xD1CE_0F0A_4095;

/// The coded horses of one race.
pub struct Coded {
    horses: BTreeMap<u32, Horse>,
    /// The news of the last ticks, the newest at the back.
    news: VecDeque<News>,
    /// The number each rider goes by in the views, by rider id.
    who: BTreeMap<u32, u32>,
    seed: u64,
}

struct Horse {
    code: Code,
    memory: Memory,
    failed: bool,
}

/// What can change from one tick to the next without a rider seeing it come.
struct News {
    riders: Vec<Rider>,
    entities: Vec<Entity>,
    taken: Vec<u32>,
}

/// A horse's code crashed: its prebuilt strategy rides on.
#[derive(Debug, Clone, PartialEq)]
pub struct Crash {
    /// Rider id.
    pub id: u32,
    pub why: String,
}

impl Coded {
    /// The horses (by rider id) that ride by code in the race on `seed`.
    pub fn new(seed: u32, sim: &Sim, horses: impl IntoIterator<Item = (u32, Code)>) -> Self {
        let seed = seed as u64;
        // In an order that says nothing: the ids tell people from horses.
        let mut ids: Vec<u32> = sim.riders.iter().map(|r| r.id).collect();
        ids.sort_by_key(|&id| (Rng::new(seed ^ WHO_SALT ^ (id as u64) << 32).next_u64(), id));
        Self {
            horses: horses
                .into_iter()
                .map(|(id, code)| {
                    let horse = Horse {
                        code,
                        memory: [0.0; 64],
                        failed: false,
                    };
                    (id, horse)
                })
                .collect(),
            news: VecDeque::new(),
            who: (0..).zip(ids).map(|(k, id)| (id, k)).collect(),
            seed,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.horses.is_empty()
    }

    /// Does this rider ride by code (and it hasn't crashed)?
    pub fn rides(&self, id: u32) -> bool {
        self.horses.get(&id).is_some_and(|h| !h.failed)
    }

    /// What the coded horses do in the tick `ride` is about to take, by rider
    /// id: none for one that has finished or whose code crashed (its bot
    /// rides, see [`Ride::step`]). Also says whose code crashed just now.
    /// To be called once every tick, from the first.
    pub fn answers(&mut self, ride: &Ride) -> (BTreeMap<u32, Input>, Vec<Crash>) {
        let (mut inputs, mut crashes) = (BTreeMap::new(), Vec::new());
        if self.horses.is_empty() {
            return (inputs, crashes);
        }
        self.news.push_back(News {
            riders: ride.sim.riders.clone(),
            entities: ride.sim.entities.clone(),
            taken: ride.sim.taken_orbs().collect(),
        });
        if self.news.len() > HORSE_REACTION + 1 {
            self.news.pop_front();
        }
        let standing = ride.race.view();
        for (&id, horse) in self.horses.iter_mut().filter(|(_, h)| !h.failed) {
            let finished = ride.race.has_finished(id);
            let Some(me) = ride.sim.index_of(id).filter(|_| !finished) else {
                continue;
            };
            if ride.race.waiting() {
                inputs.insert(id, Input::default());
                continue;
            }
            let eyes = Eyes {
                sim: &ride.sim,
                me,
                news: &self.news[0],
                age: (self.news.len() - 1) as f32 * ride.sim.dt,
                who: &self.who,
            };
            let view = eyes.view(&standing, self.seed);
            let memory = &mut horse.memory;
            match catch_unwind(AssertUnwindSafe(|| (horse.code)(&view, memory))) {
                Ok(answer) => {
                    inputs.insert(id, input(&answer));
                }
                Err(panic) => {
                    horse.failed = true;
                    let why = panic
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_default();
                    crashes.push(Crash { id, why });
                }
            }
        }
        (inputs, crashes)
    }
}

/// An answer as a player's input; steering that is no number is none.
fn input(answer: &Answer) -> Input {
    let press = |pressed: bool, button: u8| if pressed { button } else { 0 };
    Input {
        steer: Input::quantize_steer(answer.steer),
        buttons: press(answer.kick, Input::KICK)
            | press(answer.jump, Input::JUMP)
            | press(answer.cast, Input::MAGIC)
            | press(answer.brake, Input::BRAKE),
    }
}

/// One horse looking around.
struct Eyes<'a> {
    sim: &'a Sim,
    /// Which of its riders it is.
    me: usize,
    /// What it has noticed of the others, `age` seconds old.
    news: &'a News,
    age: f32,
    who: &'a BTreeMap<u32, u32>,
}

impl Eyes<'_> {
    fn rider(&self) -> &Rider {
        &self.sim.riders[self.me]
    }

    fn ahead(&self, s: f64) -> f32 {
        signed_delta(self.rider().s, s)
    }

    fn view(&self, standing: &RaceView, seed: u64) -> View {
        let others = self.others();
        let mut rng = Rng::new(
            seed ^ DICE_SALT
                ^ self.sim.tick.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (self.rider().id as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
        );
        View {
            dt: self.sim.dt,
            dice: [(); 4].map(|()| rng.next_f32()),
            me: self.own(),
            road: self.road(),
            riders: (others.iter())
                .filter(|o| o.ahead.abs() <= api::SIGHT)
                .copied()
                .collect(),
            hazards: self.hazards(),
            orbs: self.orbs(),
            race: self.race(standing, &others),
        }
    }

    fn own(&self) -> api::Me {
        let r = self.rider();
        api::Me {
            x: r.x,
            speed: r.speed,
            side_speed: r.side_speed,
            settles_at: r.settles_at(self.sim.dt),
            on_foot: !r.is_mounted(),
            airborne: r.airborne,
            flying: r.launch.is_some(),
            can_kick: r.can_kick(),
            can_jump: r.can_jump(),
            brake: r.brake_level,
            since_brake: BRAKE_HOLD - r.brake_hold,
            held: r.held.map(spell),
            shield: r.shield,
            wind: r.wind,
            stumble: r.stumble,
            boost: r.boost,
            slingshot: r.slingshot,
            thunder: r.thunder,
            wake: self.sim.surroundings(self.me).wake_strength(),
            tow: r.tow,
        }
    }

    fn road(&self) -> api::Road {
        let (world, s) = (&self.sim.world, self.rider().s);
        let sight = api::SIGHT;
        let step = SEGMENT_LENGTH as f64;
        let first = (s / step).floor() * step;
        let mut bends = [0.0; api::BENDS];
        for (k, bend) in bends.iter_mut().enumerate() {
            *bend = world.curve_at(first + k as f64 * step);
        }
        let site = |kind, s, side| api::Site {
            kind,
            ahead: self.ahead(s),
            side,
        };
        let sites = world.sites_near(s, sight).into_iter().map(|h| {
            let tree = h.kind == crate::hazards::HazardKind::Tree;
            let kind = if tree {
                api::HazardKind::Tree
            } else {
                api::HazardKind::Boulder
            };
            site(kind, h.s, h.side)
        });
        let cattle = (world.stampedes_near(s, sight).into_iter())
            .map(|h| site(api::HazardKind::Cattle, h.s, h.side));
        api::Road {
            bends,
            bends_from: self.ahead(first),
            rain: (world.rain_near(s, sight).iter())
                .map(|r| api::Stretch {
                    start: self.ahead(r.s),
                    // No further than it sees.
                    end: self.ahead(r.s + r.length as f64).min(sight),
                })
                .collect(),
            things: (world.obstacles_near(s, sight).iter())
                .map(|o| {
                    let ((start, end), (left, right)) = (o.span(), o.blocked());
                    api::Thing {
                        kind: match o.kind {
                            ObstacleKind::Rock => api::ThingKind::Rock,
                            ObstacleKind::Mud => api::ThingKind::Mud,
                            ObstacleKind::Pad => api::ThingKind::Pad,
                            ObstacleKind::Ramp => api::ThingKind::Ramp,
                        },
                        start: self.ahead(start),
                        end: self.ahead(end),
                        left,
                        right,
                    }
                })
                .collect(),
            cliffs: (world.cliffs_near(s, sight).iter())
                .map(|c| api::Cliff {
                    ahead: self.ahead(c.s),
                    drop: c.drop,
                })
                .collect(),
            bridges: (world.bridges_near(s, sight).iter())
                .map(|b| api::Bridge {
                    start: self.ahead(b.s),
                    end: self.ahead(b.s + b.length as f64),
                    beam_left: b.beam_min,
                    beam_right: b.beam_max,
                })
                .collect(),
            sites: sites.chain(cattle).collect(),
        }
    }

    /// Every other rider, where they would be by now, in road order.
    fn others(&self) -> Vec<api::Other> {
        let me = self.rider().id;
        let mut others: Vec<api::Other> = (self.news.riders.iter())
            .filter(|o| o.id != me)
            .map(|o| {
                let (along, across) = if o.is_mounted() {
                    (o.speed * self.age, o.side_speed * self.age)
                } else {
                    // Tumbling to a stop.
                    let t = self.age.min(o.speed / TUMBLE_DECELERATION);
                    (o.speed * t - 0.5 * TUMBLE_DECELERATION * t * t, 0.0)
                };
                api::Other {
                    who: self.who.get(&o.id).copied().unwrap_or_default(),
                    ahead: self.ahead(o.s + along as f64),
                    x: (o.x + across).clamp(-FIELD_HALF_WIDTH, FIELD_HALF_WIDTH),
                    speed: o.speed,
                    side_speed: o.side_speed,
                    on_foot: !o.is_mounted(),
                    airborne: o.airborne,
                    stumbling: o.stumble > 0.0,
                    shield: o.shield > 0.0,
                    thunder: o.thunder,
                }
            })
            .collect();
        others.sort_by(|a, b| a.ahead.total_cmp(&b.ahead));
        others
    }

    fn hazards(&self) -> List<api::Hazard, 48> {
        let seen = |h: &api::Hazard| h.end >= -HAZARDS_BEHIND && h.start <= api::SIGHT;
        let all = self.news.entities.iter().filter_map(|e| self.hazard(e));
        all.filter(seen).collect()
    }

    /// A thing on the road as it would be by now (`None`: gone).
    fn hazard(&self, e: &Entity) -> Option<api::Hazard> {
        let mut e = *e;
        e.ttl -= self.age;
        if e.ttl <= 0.0 {
            return None;
        }
        let mine = e.owner == self.rider().id;
        let still = |kind, (left, right): (f32, f32), reach: f32, e: &Entity| api::Hazard {
            kind,
            start: self.ahead(e.s) - reach,
            end: self.ahead(e.s) + reach,
            left,
            right,
            ..api::Hazard::default()
        };
        Some(match e.kind {
            EntityKind::Tree | EntityKind::Boulder => {
                let gone_in = if e.kind == EntityKind::Tree {
                    HAZARD_REARM_TIME
                } else {
                    0.0
                };
                if hazard_phase(&e) == HazardPhase::Gone {
                    return None;
                }
                let (left, right, reach) = hazard_extent(&e);
                let kind = if e.kind == EntityKind::Tree {
                    api::HazardKind::Tree
                } else {
                    api::HazardKind::Boulder
                };
                api::Hazard {
                    lands_in: (e.ttl - gone_in - HAZARD_DOWN_TIME).max(0.0),
                    ..still(kind, (left, right), reach, &e)
                }
            }
            EntityKind::Stampede => {
                if stampede_phase(&e) != StampedePhase::Running {
                    return None;
                }
                e.s -= (STAMPEDE_SPEED * self.age) as f64;
                let (left, right, front, back) = stampede_extent(&e);
                api::Hazard {
                    kind: api::HazardKind::Cattle,
                    start: self.ahead(front),
                    end: self.ahead(back),
                    left,
                    right,
                    speed: -STAMPEDE_SPEED,
                    ..api::Hazard::default()
                }
            }
            EntityKind::Vine => api::Hazard {
                mine,
                ..still(
                    api::HazardKind::Vine,
                    (e.x - VINE_HALF_WIDTH, e.x + VINE_HALF_WIDTH),
                    VINE_REACH,
                    &e,
                )
            },
            EntityKind::Lasso => {
                e.s += (LASSO_SPEED * self.age) as f64;
                api::Hazard {
                    mine,
                    speed: LASSO_SPEED,
                    ..still(api::HazardKind::Lasso, (e.x, e.x), 0.0, &e)
                }
            }
        })
    }

    fn orbs(&self) -> List<api::Orb, 16> {
        let there = |o: &&Orb| !self.news.taken.contains(&o.id);
        let near = self.sim.world.orbs_near(self.rider().s, api::SIGHT);
        (near.iter().filter(there))
            .map(|o| api::Orb {
                ahead: self.ahead(o.s),
                x: o.x,
            })
            .collect()
    }

    fn race(&self, standing: &RaceView, others: &[api::Other]) -> api::Race {
        let r = self.rider();
        let line = standing.lines.iter().position(|l| l.id == r.id);
        let finish = standing.rules.line(standing.rules.laps);
        let near = |ahead: bool| {
            (others.iter().map(|o| o.ahead))
                .filter(|&d| (d >= 0.0) == ahead)
                .map(f32::abs)
                .min_by(f32::total_cmp)
        };
        api::Race {
            time: standing.time,
            lap: line.map_or(0, |k| standing.lines[k].laps) + 1,
            laps: standing.rules.laps,
            to_go: self.ahead(finish).max(0.0),
            done: ((r.s / finish) as f32).clamp(0.0, 1.0),
            place: line.map_or(0, |k| k as u32 + 1),
            riders: standing.lines.len() as u32,
            gap_ahead: near(true),
            gap_behind: near(false),
        }
    }
}

fn spell(spell: Spell) -> api::Spell {
    match spell {
        Spell::Shield => api::Spell::Shield,
        Spell::Thunder => api::Spell::Thunder,
        Spell::Wind => api::Spell::Wind,
        Spell::Vine => api::Spell::Vine,
        Spell::Lasso => api::Spell::Lasso,
    }
}

/// The rules the horses' code reckons with are the game's.
const _: () = {
    assert!(api::GALLOP_SPEED == GALLOP_SPEED);
    assert!(api::CANTER_SPEED == CANTER_SPEED);
    assert!(api::TROT_SPEED == TROT_SPEED);
    assert!(api::SIGHT == crate::protocol::INTEREST_RADIUS);
    assert!(api::REACTION == HORSE_REACTION as f32 / crate::DEFAULT_TICK_RATE as f32);
    assert!(api::ROAD_HALF_WIDTH == crate::world::ROAD_HALF_WIDTH);
    assert!(api::BRAKE_STEP == BRAKE_STEP && api::BRAKE_HOLD == BRAKE_HOLD);
    assert!(api::HORSE_LENGTH == HORSE_LENGTH && api::HORSE_WIDTH == HORSE_WIDTH);
    assert!(api::WAKE_MAX == WAKE_MAX && api::WAKE_HALF_WIDTH == WAKE_HALF_WIDTH);
    assert!(api::SLINGSHOT_MIN_TOW == SLINGSHOT_MIN_TOW);
    assert!(api::SIDE_KICK_BEHIND == SIDE_KICK_BEHIND);
    assert!(api::SIDE_KICK_AHEAD == SIDE_KICK_AHEAD);
    assert!(api::SIDE_KICK_MIN == SIDE_KICK_MIN && api::SIDE_KICK_MAX == SIDE_KICK_MAX);
    assert!(api::THUNDER_REACH == THUNDER_REACH);
    assert!(api::JUMP_AIRTIME == JUMP_AIRTIME);
    assert!(api::STOMP_REACH == STOMP_REACH && api::STOMP_HALF_WIDTH == STOMP_HALF_WIDTH);
    assert!(api::ROCK_SAFE_SPEED == ROCK_SAFE_SPEED);
    assert!(api::MUD_SLIP_SPEED == MUD_SLIP_SPEED);
    assert!(api::LAUNCH_MIN_SPEED == LAUNCH_MIN_SPEED && api::LANDING_STEER == LANDING_STEER);
    assert!(api::LASSO_RANGE == LASSO_RANGE);
    assert!(api::STAMPEDE_SPEED == STAMPEDE_SPEED);
    assert!(api::STEER_BASE == STEER_BASE && api::STEER_PER_SPEED == STEER_PER_SPEED);
    assert!(api::STEER_RESPONSE_SLOW == STEER_RESPONSE_SLOW);
    assert!(api::STEER_RESPONSE_GALLOP == STEER_RESPONSE_GALLOP);
    assert!(api::CURVE_DRIFT == CURVE_DRIFT);
    assert!(api::RAIN_DRIFT == RAIN_DRIFT && api::RAIN_GRIP == RAIN_GRIP);
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::BotLevel;
    use crate::hazards::{Bridge, HazardKind, HazardSite, Hazards, Rain};
    use crate::obstacles::Obstacle;
    use crate::race::RaceRules;
    use crate::ride::Bots;
    use crate::world::{Segment, World};

    const RATE: u32 = 20;

    /// A gently winding road with these things on it.
    fn road(obstacles: Vec<Obstacle>, orbs: Vec<f64>, hazards: Hazards) -> World {
        let segment = |k: usize| Segment {
            curve: ((k % 40) as f32 - 20.0) * 0.0002,
            height: 0.0,
        };
        let orb = |(k, s): (usize, f64)| Orb {
            id: k as u32,
            s,
            x: 1.5,
        };
        World::from_segments((0..600).map(segment).collect())
            .with_obstacles(obstacles)
            .with_orbs(orbs.into_iter().enumerate().map(orb).collect())
            .with_hazards(hazards)
    }

    fn news(sim: &Sim) -> News {
        News {
            riders: sim.riders.clone(),
            entities: sim.entities.clone(),
            taken: sim.taken_orbs().collect(),
        }
    }

    /// What the first rider sees with this `news`, `ticks` old.
    fn look(sim: &Sim, news: &News, ticks: u32) -> View {
        let who = (0..).zip(&sim.riders).map(|(k, r)| (r.id, k)).collect();
        let eyes = Eyes {
            sim,
            me: 0,
            news,
            age: ticks as f32 * sim.dt,
            who: &who,
        };
        let (race, _) = crate::race::Race::new(RaceRules::new(1, 3), 1, RATE, &[], 2);
        eyes.view(&race.view(), 1)
    }

    #[test]
    fn what_is_out_of_sight_changes_nothing() {
        let bridge = |s| Bridge {
            s,
            length: 8.0,
            beam_min: -1.0,
            beam_max: 0.4,
        };
        let site = |s| HazardSite {
            id: 1,
            kind: HazardKind::Tree,
            s,
            side: 1.0,
            trigger: 60.0,
        };
        let near = |far: bool| {
            let mut obstacles = vec![Obstacle::rock(150.0, 2.0), Obstacle::pad(260.0, -3.0)];
            let mut orbs = vec![130.0];
            let mut hazards = Hazards {
                bridges: vec![bridge(210.0)],
                sites: vec![site(180.0)],
                // The end of the rain is out of sight.
                rain: vec![Rain {
                    s: 250.0,
                    length: if far { 900.0 } else { 600.0 },
                }],
                ..Hazards::default()
            };
            if far {
                obstacles.push(Obstacle::rock(303.0, 0.0));
                orbs.push(302.0);
                hazards.bridges.push(bridge(310.0));
                hazards.sites.push(site(305.0));
            }
            let mut sim = Sim::new(road(obstacles, orbs, hazards), 1, RATE);
            sim.add_rider_at(100.0, 0.0);
            let view = look(&sim, &news(&sim), 0);
            assert_eq!((view.road.things.len(), view.orbs.len()), (2, 1));
            assert_eq!((view.road.bridges.len(), view.road.sites.len()), (1, 1));
            assert!(view.road.rain_at(199.0) && !view.road.rain_at(149.0));
            view
        };
        assert_eq!(near(false), near(true));
    }

    #[test]
    fn the_road_and_the_rules_are_the_games() {
        let mut sim = Sim::new(World::generate(5), 5, RATE);
        sim.add_rider_at(1234.5, 0.0);
        let view = look(&sim, &news(&sim), 0);
        for k in 0..400 {
            let ahead = k as f32 * 0.5;
            let real = sim.world.curve_at(1234.5 + ahead as f64);
            assert!((view.road.bend_at(ahead) - real).abs() < 1e-5, "{ahead} m");
        }
        for k in 0..60 {
            let v = k as f32 * 0.6;
            assert_eq!(api::steer_rate(v), crate::rider::steer_rate(v));
            assert_eq!(api::steer_response(v), crate::rider::steer_response(v));
            assert_eq!(
                api::steer_reach(v, 30.0),
                crate::rider::steer_reach(v, 30.0)
            );
            let (root, real) = (api::sqrt(v * v * 0.37), (v * v * 0.37).sqrt());
            assert!((root - real).abs() <= real * 1e-6, "{root} {real}");
        }
        assert_eq!((api::sqrt(-1.0), api::sqrt(f32::NAN)), (0.0, 0.0));
    }

    #[test]
    fn news_comes_late_but_whoever_rides_on_is_where_they_are() {
        let world = road(vec![], vec![], Hazards::default());
        let mut sim = Sim::new(world, 1, RATE);
        sim.add_rider_at(100.0, 0.0);
        sim.add_rider_at(120.0, 3.0);
        for r in &mut sim.riders {
            r.speed = GALLOP_SPEED;
        }
        let before = news(&sim);
        // The one ahead rides on, a tree starts to fall.
        let tree = falling_tree();
        sim.entities.push(tree);
        for _ in 0..HORSE_REACTION {
            for r in &mut sim.riders {
                r.s += (r.speed * sim.dt) as f64;
            }
        }
        let view = look(&sim, &before, HORSE_REACTION as u32);
        assert_eq!(view.riders.len(), 1);
        assert!((view.riders[0].ahead - 20.0).abs() < 1e-3);
        assert!(view.hazards.is_empty(), "it hasn't noticed the tree");
        assert_eq!(look(&sim, &news(&sim), 0).hazards.len(), 1);
        // Had they stopped dead, it would still see them riding.
        sim.riders[1].s = 120.0;
        sim.riders[1].speed = 0.0;
        let view = look(&sim, &before, HORSE_REACTION as u32);
        assert_eq!(view.riders[0].speed, GALLOP_SPEED);
        assert!((view.riders[0].ahead - 20.0).abs() < 1e-3);
    }

    #[test]
    fn a_falling_tree_lands_when_it_says() {
        let world = road(vec![], vec![], Hazards::default());
        let mut sim = Sim::new(world, 1, RATE);
        sim.add_rider_at(100.0, 0.0);
        let tree = falling_tree();
        sim.entities.push(tree);
        let seen = look(&sim, &news(&sim), HORSE_REACTION as u32).hazards[0];
        assert!((seen.lands_in - (HAZARD_FALL_TIME - 0.25)).abs() < 1e-4);
        assert_eq!((seen.right, seen.left), (9.4, 9.4 - TREE_LENGTH));
        sim.entities[0].ttl = HAZARD_REARM_TIME + 1.0;
        assert_eq!(look(&sim, &news(&sim), 0).hazards[0].lands_in, 0.0);
        sim.entities[0].ttl = HAZARD_REARM_TIME - 1.0;
        assert!(look(&sim, &news(&sim), 0).hazards.is_empty(), "cleared");
    }

    fn falling_tree() -> Entity {
        Entity {
            id: 1,
            kind: EntityKind::Tree,
            s: 170.0,
            x: 9.4,
            ttl: HAZARD_FALL_TIME + HAZARD_DOWN_TIME + HAZARD_REARM_TIME,
            owner: 1,
        }
    }

    fn steady(v: &View, _: &mut Memory) -> Answer {
        Answer {
            steer: v.steer_for_bend(0.0) - v.me.settles_at * 0.4,
            ..Answer::default()
        }
    }

    /// Nonsense for answers, everything pressed.
    fn nonsense(v: &View, _: &mut Memory) -> Answer {
        Answer {
            steer: [f32::NAN, f32::INFINITY, -1e30, 7.0][(v.dice[0] * 3.9) as usize],
            kick: true,
            jump: true,
            cast: true,
            brake: true,
        }
    }

    /// Rides well for ten seconds, then looks at a rider who isn't there.
    fn crashes(v: &View, memory: &mut Memory) -> Answer {
        memory[0] += v.dt;
        if memory[0] > 10.0 {
            return Answer {
                steer: v.riders[v.riders.len()].x,
                ..Answer::default()
            };
        }
        steady(v, memory)
    }

    #[test]
    fn crashing_and_senseless_code_troubles_nobody_else() {
        let mut ride = Ride::new(
            RaceRules::new(1, 3),
            4,
            RATE,
            &[],
            &Bots::Level(8, BotLevel::Hard),
        );
        let ids: Vec<u32> = ride.sim.riders.iter().map(|r| r.id).collect();
        let horses = [
            (ids[0], crashes as Code),
            (ids[1], nonsense),
            (ids[2], steady),
        ];
        let mut coded = Coded::new(4, &ride.sim, horses);
        let mut all = Vec::new();
        while !ride.race.over() {
            let waiting = ride.race.waiting();
            let (answers, crashes) = coded.answers(&ride);
            assert!(!waiting || answers.values().all(|i| *i == Input::default()));
            for c in crashes {
                let time = ride.race.view().time;
                assert!((time - 10.0).abs() < 0.2, "{time}");
                all.push(c);
            }
            ride.step(|r| Some((*answers.get(&r.id)?, None)));
        }
        assert_eq!(all.len(), 1, "once: {all:?}");
        assert!(all[0].id == ids[0] && all[0].why.contains("out of bounds"));
        assert!(!coded.rides(ids[0]) && coded.rides(ids[2]));
        let view = ride.race.view();
        let finished = |id| view.lines.iter().any(|l| l.id == id && l.finish.is_some());
        // (The other two with code don't know what a bridge is.)
        for &id in ids.iter().filter(|&&id| id != ids[1] && id != ids[2]) {
            assert!(finished(id), "rider {id} didn't finish");
        }
    }

    #[test]
    fn the_numbers_riders_go_by_do_not_tell_people_from_horses() {
        let first = |seed: u32| {
            let bots = Bots::Level(6, BotLevel::Hard);
            let people = [1, 2, 3, 4, 5, 6];
            let ride = Ride::new(RaceRules::new(1, 3), seed, RATE, &people, &bots);
            let who = Coded::new(seed, &ride.sim, []).who;
            let mut numbers: Vec<u32> = who.values().copied().collect();
            numbers.sort_unstable();
            assert_eq!(numbers, (0..12).collect::<Vec<_>>());
            who[&1]
        };
        let seen: std::collections::BTreeSet<u32> = (0..40).map(first).collect();
        assert!(seen.len() > 8 && seen.contains(&11), "{seen:?}");
    }
}
