//! Simple computer riders: race at full speed, tuck in behind riders ahead
//! (the slipstream carries them up), steer through orbs and cast their
//! spell when it helps, ride over speed pads and off ramps, steer around
//! rocks, mud and fallen trees (or jump them) and charging herds of cattle,
//! pump the brake for bends and in mud, take cliffs straight, ride the beam
//! of a broken bridge or jump its hole. Each has a skill (M16 B, `BOT_*` in
//! tuning.rs): weak ones brake early, see things late, wander off their
//! line, miss boosts and have the odd lapse; strong ones race. They pull out
//! to pass before the horse ahead holds them up (M42). Nobody waits for the riders behind (M16 B).
//! They kick only rarely (M15: players should score off them, not the other
//! way round) and now and then land on a rider ahead. Deterministic (own
//! RNG), so the server can run the same bots.

use serde::{Deserialize, Serialize};

use crate::horses::Style;
use crate::magic::EntityKind;
use crate::magic::Spell;
use crate::obstacles::ObstacleKind;
use crate::rider::{Input, Rider, steer_rate, steer_reach};
use crate::rng::Rng;
use crate::sim::{
    HazardPhase, Sim, StampedePhase, hazard_extent, hazard_phase, stampede_extent, stampede_phase,
};
use crate::tuning::{
    BOT_BEND_LOOK, BOT_BEND_STEER, BOT_BONUS_LOOK, BOT_CAST_CHANCE, BOT_DRAFT_LOOK, BOT_HERD_LOOK,
    BOT_HOLD_AT_MOST, BOT_LAPSE_PER_S, BOT_LAPSE_S, BOT_OBSTACLE_LOOK, BOT_SKILL_EASY,
    BOT_SKILL_HARD, BOT_SKILL_MEDIUM, BOT_SLING_AT, BOT_WANDER, CANTER_SPEED, CURVE_DRIFT,
    GALLOP_SPEED, HORSE_LENGTH, HORSE_WIDTH, JUMP_AIRTIME, MUD_SLIP_SPEED, RAIN_DRIFT, RAIN_GRIP,
    ROCKFALL_SPREAD, STAMPEDE_SPEED, STOMP_HALF_WIDTH, TROT_SPEED,
};
use crate::world::{ROAD_HALF_WIDTH, signed_delta};

/// Bots throw a held lasso at a rider at most this far ahead (metres), well
/// short of its range: they aren't out to pull everyone down from afar.
const BOT_LASSO_RANGE: f32 = 30.0;

/// Bots tuck in exactly behind a rider up to `BOT_DRAFT_LOOK` ahead (in
/// their line, where the wake is strongest) and pull out `PASS_GAP` metres
/// beside them, for a slingshot, once the tow charge reaches `BOT_SLING_AT`
/// within `SLING_FROM` metres of them (or anyway closer than `PASS_FROM`:
/// just before their horse's tail holds them up, M42).
const PASS_FROM: f32 = HORSE_LENGTH + 1.5;
const SLING_FROM: f32 = 5.0;
const PASS_GAP: f32 = 1.8;
/// Riders this much slower than us (m/s; more than the slipstream gives) are
/// ridden around like a rock.
const SLOW_BY: f32 = 8.0;
/// Bots keep this far inside the road edge, and this far clear of
/// obstacles sideways.
const LANE_LIMIT: f32 = 5.5;
const OBSTACLE_MARGIN: f32 = 0.5;
/// Kept from a charging herd on top of [`OBSTACLE_MARGIN`].
const HERD_MARGIN: f32 = 0.8;
/// Cliffs this close ahead are ridden straight at canter or faster.
const CLIFF_LOOK_AHEAD: f32 = 45.0;
/// With a rider in kick reach, a bot kicks with this chance per second,
/// times its aggression: rarely.
const KICK_PER_S: f32 = 0.1;
/// Lined up to land on a rider ahead: this chance per tick, times aggression.
const STOMP_CHANCE: f32 = 0.05;
/// It steers this hard for each metre off its line (full steering: 1).
const STEER_GAIN: f32 = 0.45;
/// It steers for the bend this far ahead of it, seconds at its speed.
const BEND_LEAD: f32 = 0.3;
/// A broken bridge this close ahead: full speed, for the beam or a jump.
const BRIDGE_LOOK_AHEAD: f32 = 80.0;
/// Bots pump the brake (M15 F) at most this often, seconds.
const BRAKE_EVERY: f32 = 0.15;

/// How good a race's bots are (M19 D): the range their skills come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BotLevel {
    Easy,
    /// Weak and strong ones mixed, as on the endless road.
    #[default]
    Medium,
    Hard,
}

impl BotLevel {
    /// As the page calls it; anything unknown is medium.
    pub fn from_name(name: &str) -> Self {
        match name {
            "easy" => BotLevel::Easy,
            "hard" => BotLevel::Hard,
            _ => BotLevel::Medium,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BotLevel::Easy => "easy",
            BotLevel::Medium => "medium",
            BotLevel::Hard => "hard",
        }
    }

    fn skills(self) -> (f32, f32) {
        match self {
            BotLevel::Easy => BOT_SKILL_EASY,
            BotLevel::Medium => BOT_SKILL_MEDIUM,
            BotLevel::Hard => BOT_SKILL_HARD,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Bot {
    rng: Rng,
    /// 0..1: how well it rides (M16 B; see `BOT_*` in tuning.rs).
    skill: f32,
    /// 0..1: how keen to kick and land on riders.
    aggression: f32,
    /// Off its wanted line by this much (weak bots wander), and time until
    /// a new offset.
    wander: f32,
    wander_timer: f32,
    /// Seconds left of a lapse (riding without care).
    lapse: f32,
    /// Cruising lane (lateral offset) and time until picking a new one.
    lane: f32,
    lane_timer: f32,
    /// Seconds the current spell has been held.
    held_for: f32,
    /// How it rides beyond its skill (M30 B: a horse's strategy; the
    /// default for everyone else), and where its race ends (0: no race).
    style: Style,
    finish_s: f64,
}

impl Bot {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed ^ 0xB07_B07);
        Self {
            aggression: rng.range(0.3, 1.0),
            lane: rng.range(-4.5, 4.5),
            lane_timer: rng.range(2.0, 6.0),
            held_for: 0.0,
            skill: rng.range(0.0, 1.0),
            wander: 0.0,
            wander_timer: 0.0,
            lapse: 0.0,
            rng,
            style: Style::default(),
            finish_s: 0.0,
        }
    }

    /// A bot for a race of this level.
    pub fn of_level(seed: u64, level: BotLevel) -> Self {
        let mut bot = Self::new(seed);
        let (from, to) = level.skills();
        bot.skill = from + (to - from) * bot.skill;
        bot
    }

    /// A bot that rides as well as `skill` (0 weak .. 1 strong), for a horse
    /// of the featured race's stable (M30 A).
    pub fn with_skill(seed: u64, skill: f32) -> Self {
        Self {
            skill: skill.clamp(0.0, 1.0),
            ..Self::new(seed)
        }
    }

    /// A horse of the featured race's stable (M30 B): it rides by `style`
    /// in a race that ends at `finish_s`.
    pub fn horse(seed: u64, skill: f32, style: Style, finish_s: f64) -> Self {
        Self {
            style,
            finish_s,
            ..Self::with_skill(seed, skill)
        }
    }

    /// Still holding back (a closer, early in the race: no slingshot)?
    fn holding_back(&self, r: &Rider) -> bool {
        self.finish_s > 0.0 && r.s < self.style.go_at as f64 * self.finish_s
    }

    /// How well it rides, 0 (weak) to 1 (strong).
    pub fn skill(&self) -> f32 {
        self.skill
    }

    /// The value for our skill between a `(weak, strong)` pair.
    fn at(&self, (weak, strong): (f32, f32)) -> f32 {
        weak + (strong - weak) * self.skill
    }

    /// Decides the input for rider `me` (an index into `sim.riders`): where
    /// to ride (the line it wants, then out of the way of obstacles and onto
    /// a bridge's beam), how to steer there, which buttons to press.
    pub fn think(&mut self, sim: &Sim, me: usize) -> Input {
        let r = &sim.riders[me];
        if !r.is_mounted() {
            // Running back to the horse is automatic.
            return Input::default();
        }
        let careless = self.update_moods(sim.dt);
        let target_x = self.wanted_line(sim, me) + self.wander;
        let share = self.at(BOT_BEND_STEER) * self.style.bends;
        let bend = bend_speed(sim, me, share, self.at(BOT_BEND_LOOK));
        let mut plan = if careless {
            Plan {
                target_x,
                want: GALLOP_SPEED,
                jump: false,
            }
        } else {
            let look = (self.at(BOT_OBSTACLE_LOOK), self.at(BOT_HERD_LOOK));
            avoid_obstacles(sim, me, target_x, bend, look)
        };
        if self.holding_back(r) {
            // Close behind someone: stay in their wake rather than pass.
            if let Some((o, _)) = draft_target(sim, me, SLING_FROM) {
                plan.want = plan.want.min(o.speed);
            }
        }
        let bridge = cross_bridge(sim, me, &mut plan);
        // To hold a narrow beam, steer for the bend as it is right here.
        let lead = if bridge { 0.0 } else { BEND_LEAD };
        let steer = steering(sim, me, plan.target_x, careless, lead);

        let mut buttons = 0;
        if self.decide_magic(sim, me) {
            buttons |= Input::MAGIC;
        }
        if plan.jump {
            buttons |= Input::JUMP;
        } else if self.decide_kick(sim, me, steer) {
            buttons |= Input::KICK;
        } else if !bridge && self.decide_stomp(sim, me) {
            buttons |= Input::JUMP;
        }
        // Pump the brake toward the wanted speed, and in any case for a bend
        // taken too fast (a boost or the pull can carry a bot past what the
        // bend allows even with no other reason to slow down).
        let too_fast_for_bend = r.speed > bend + 1.0;
        if !careless
            && (plan.want < GALLOP_SPEED || too_fast_for_bend)
            && r.brake_press_for(plan.want.min(bend), BRAKE_EVERY)
        {
            buttons |= Input::BRAKE;
        }
        Input {
            steer: Input::quantize_steer(steer),
            buttons,
        }
    }

    /// Moves between lanes now and then; weak bots drift off the line they
    /// want and now and then lapse. Returns whether it rides carelessly (a
    /// lapse) this tick. (The rolls come in this order every tick.)
    fn update_moods(&mut self, dt: f32) -> bool {
        self.lane_timer -= dt;
        if self.lane_timer <= 0.0 {
            self.lane = self.rng.range(-4.5, 4.5);
            self.lane_timer = self.rng.range(3.0, 9.0);
        }
        self.wander_timer -= dt;
        if self.wander_timer <= 0.0 {
            self.wander = self.rng.range(-1.0, 1.0) * self.at(BOT_WANDER);
            self.wander_timer = self.rng.range(1.0, 3.0);
        }
        if self.lapse > 0.0 {
            self.lapse -= dt;
        } else if self.rng.chance(self.at(BOT_LAPSE_PER_S) * dt) {
            self.lapse = BOT_LAPSE_S;
        }
        self.lapse > 0.0
    }

    /// The sideways line it wants: an orb or a pad or ramp, whichever comes
    /// first (orb rows are close together, so an orb further on mustn't
    /// steer it past a ramp), else the slipstream of a rider ahead (pulling
    /// out beside them for a slingshot), else its lane.
    fn wanted_line(&self, sim: &Sim, me: usize) -> f32 {
        let r = &sim.riders[me];
        let look = self.at(BOT_BONUS_LOOK);
        let orb = orb_ahead(sim, me, look * self.style.orbs).filter(|_| r.held.is_none());
        let bonus = bonus_ahead(sim, me, look * self.style.boosts);
        let first = match (orb, bonus) {
            (Some(o), Some(b)) => Some(if b.1 < o.1 { b } else { o }),
            (o, b) => o.or(b),
        };
        if let Some((x, _)) = first {
            return x;
        }
        let Some((o, ds)) = draft_target(sim, me, self.at(BOT_DRAFT_LOOK) * self.style.draft)
        else {
            return self.lane;
        };
        // Pull out for the slingshot, keeping out once it fires; else sit
        // dead centre.
        let sling_at = (self.style.sling_at).unwrap_or_else(|| self.at(BOT_SLING_AT));
        let holding = self.holding_back(r);
        let charged = (r.tow >= sling_at && !holding) || r.slingshot > 0.0;
        if (ds < PASS_FROM && !holding) || (charged && ds <= SLING_FROM) {
            (o.x + side_to_pass(sim, me, o) * PASS_GAP).clamp(-LANE_LIMIT, LANE_LIMIT)
        } else {
            o.x
        }
    }

    /// Now and then kicks a rider in reach.
    fn decide_kick(&mut self, sim: &Sim, me: usize, steer: f32) -> bool {
        let r = &sim.riders[me];
        if !r.can_kick() {
            return false;
        }
        let side = sim.kick_aim(me, steer);
        sim.kick_target(me, side, r.thunder).is_some()
            && self
                .rng
                .chance(KICK_PER_S * self.aggression * self.style.kicks * sim.dt)
    }

    /// Casts the held spell when it helps: Shield with a rider close
    /// alongside, Thunder with a rider close by, Wind when far behind, Vine
    /// with a rider close behind in our line, Lasso with a rider ahead
    /// within [`BOT_LASSO_RANGE`]. Anything held for
    /// [`BOT_HOLD_AT_MOST`] is cast anyway (weak bots soon, at random).
    fn decide_magic(&mut self, sim: &Sim, me: usize) -> bool {
        let r = &sim.riders[me];
        let Some(spell) = r.held else {
            self.held_for = 0.0;
            return false;
        };
        self.held_for += sim.dt;
        let near = |max_ahead: f32, min_behind: f32, half_width: f32| {
            sim.riders.iter().enumerate().any(|(j, o)| {
                let ds = signed_delta(r.s, o.s);
                j != me
                    && o.is_grounded_rider()
                    && (min_behind..=max_ahead).contains(&ds)
                    && (o.x - r.x).abs() <= half_width
            })
        };
        let useful = match spell {
            Spell::Shield => r.shield == 0.0 && near(3.0, -3.0, 3.0),
            Spell::Thunder => !r.thunder && near(8.0, -8.0, 4.0),
            Spell::Wind => sim.gaps(me).0.is_some_and(|ahead| ahead > 60.0),
            Spell::Vine => near(-3.0, -25.0, 2.5),
            Spell::Lasso => sim
                .lasso_target(me)
                .is_some_and(|(_, d)| d <= BOT_LASSO_RANGE),
        };
        let chance = (self.at(BOT_CAST_CHANCE) * self.style.cast).min(1.0);
        let cast = (useful && self.rng.chance(chance)) || self.held_for > self.at(BOT_HOLD_AT_MOST);
        if cast {
            self.held_for = 0.0;
        }
        cast
    }

    /// Now and then jumps to land on a slower rider just ahead in our line.
    fn decide_stomp(&mut self, sim: &Sim, me: usize) -> bool {
        let r = &sim.riders[me];
        if !r.can_jump() {
            return false;
        }
        let lined_up = sim.riders.iter().enumerate().any(|(j, o)| {
            let ahead = signed_delta(r.s, o.s);
            let closing = r.speed - o.speed;
            let lands_at = closing * (JUMP_AIRTIME + sim.dt);
            j != me
                && o.is_grounded_rider()
                && closing > 3.0
                && (r.x - o.x).abs() < STOMP_HALF_WIDTH * 0.7
                && (ahead - lands_at).abs() < 0.6
        });
        lined_up
            && self
                .rng
                .chance(STOMP_CHANCE * self.aggression * self.style.stomps)
    }
}

/// Where a bot means to ride this tick: the sideways line, the speed it
/// wants (it brakes toward it), and whether to jump now.
struct Plan {
    target_x: f32,
    want: f32,
    jump: bool,
}

/// A broken bridge ahead: full speed, onto the beam if it can still get
/// there (and along it over the hole), else jump the hole at the right
/// moment. Returns whether there is one ahead or under us.
fn cross_bridge(sim: &Sim, me: usize, plan: &mut Plan) -> bool {
    let r = &sim.riders[me];
    let Some((b, d)) = sim.world.bridge_ahead(r.s, BRIDGE_LOOK_AHEAD) else {
        return false;
    };
    plan.want = GALLOP_SPEED;
    let on_beam = (b.beam_min + 0.2..=b.beam_max - 0.2).contains(&r.x);
    if on_beam
        || d <= 0.0
        || (b.beam_x() - r.settles_at(sim.dt)).abs() < steer_reach(r.speed, d) * 0.5
    {
        plan.target_x = b.beam_x();
    } else {
        let latest = r.speed * JUMP_AIRTIME - b.length - 0.8;
        plan.jump = r.can_jump() && d > 0.3 && d <= latest;
    }
    true
}

/// Steering toward `target_x`: cancel the bend's outward push (none in the
/// air; more in the rain; half of it in a lapse), steer toward the line,
/// from where the horse would settle, letting go now (so it straightens up in
/// time), and away from the road edge. `lead`: for the bend this many seconds ahead.
fn steering(sim: &Sim, me: usize, target_x: f32, careless: bool, lead: f32) -> f32 {
    let r = &sim.riders[me];
    let curve = sim.world.curve_at(r.s + (r.speed * lead) as f64);
    let feed_forward = if r.airborne {
        0.0
    } else if sim.world.rain_at(r.s) {
        r.speed * r.speed * curve * CURVE_DRIFT * RAIN_DRIFT / (steer_rate(r.speed) * RAIN_GRIP)
    } else {
        r.speed * r.speed * curve * CURVE_DRIFT / steer_rate(r.speed)
    };
    let feed_forward = if careless {
        feed_forward * 0.5
    } else {
        feed_forward
    };
    let mut steer = feed_forward + (target_x - r.settles_at(sim.dt)) * STEER_GAIN;
    if r.x.abs() > ROAD_HALF_WIDTH - 1.0 {
        steer -= r.x.signum() * 0.6;
    }
    steer
}

/// The fastest speed at which the bend we're in and those up to `look`
/// seconds ahead need at most `share` of the steering (weak bots dare less
/// and look less far: `BOT_BEND_STEER`, `BOT_BEND_LOOK`).
fn bend_speed(sim: &Sim, me: usize, share: f32, look: f32) -> f32 {
    let r = &sim.riders[me];
    let mut best = GALLOP_SPEED * 2.0;
    for ahead in [0.0, r.speed * look * 0.5, r.speed * look] {
        let s = r.s + ahead as f64;
        let curve = sim.world.curve_at(s).abs();
        let (push, grip) = if sim.world.rain_at(s) {
            (CURVE_DRIFT * RAIN_DRIFT, RAIN_GRIP)
        } else {
            (CURVE_DRIFT, 1.0)
        };
        let mut v = GALLOP_SPEED * 1.5;
        while v > TROT_SPEED && v * v * curve * push > share * steer_rate(v) * grip {
            v -= 1.0;
        }
        best = best.min(v);
    }
    best
}

/// The closest grounded rider up to `look` metres ahead, roughly in our
/// line, to tuck in behind, and how far ahead they are.
fn draft_target(sim: &Sim, me: usize, look: f32) -> Option<(&Rider, f32)> {
    let r = &sim.riders[me];
    sim.riders
        .iter()
        .enumerate()
        .filter(|&(j, o)| j != me && o.is_grounded_rider())
        .map(|(_, o)| (o, signed_delta(r.s, o.s)))
        .filter(|&(o, ds)| ds > 0.0 && ds < look && (o.x - r.x).abs() < 5.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The side to pass `ahead` on (-1 left, 1 right): the one with more road,
/// unless another horse is there beside us and the other side is free.
fn side_to_pass(sim: &Sim, me: usize, ahead: &Rider) -> f32 {
    let r = &sim.riders[me];
    let taken = |side: f32| {
        sim.riders.iter().any(|o| {
            let over = (o.x - ahead.x) * side;
            o.id != r.id
                && o.id != ahead.id
                && o.is_grounded_rider()
                && signed_delta(r.s, o.s).abs() < HORSE_LENGTH + 1.0
                && over > 0.0
                && over < PASS_GAP + HORSE_WIDTH
        })
    };
    let side = if ahead.x > 0.0 { -1.0 } else { 1.0 };
    if taken(side) && !taken(-side) {
        -side
    } else {
        side
    }
}

/// Adjusts the wanted line and speed for what lies ahead: rides cliffs
/// straight at canter speed or faster (no steering in the air), keeps out of
/// rocks and mud (moving to the free road nearest to where it is), brakes
/// below slipping speed in mud it can't avoid, and jumps a rock right in its
/// path.
fn avoid_obstacles(sim: &Sim, me: usize, target_x: f32, want: f32, look_s: (f32, f32)) -> Plan {
    let r = &sim.riders[me];
    let mut plan = Plan {
        target_x,
        want,
        jump: false,
    };
    if r.launch.is_some() {
        plan.target_x = r.x;
        return plan;
    }
    take_cliffs_and_ramps(sim, me, &mut plan);
    let near = things_ahead(sim, me, r.speed * look_s.0 + 6.0, look_s.1);
    plan.target_x = free_line(r, &near, plan.target_x);
    // Mud in our line close ahead: below slipping speed.
    let muddy = near.iter().any(|t| {
        t.mud && t.start < r.speed * 0.9 + 2.0 && (t.lo - 0.5..=t.hi + 0.5).contains(&r.x)
    });
    if muddy {
        plan.want = plan.want.min(MUD_SLIP_SPEED - 1.0);
    }
    // A rock, trunk or boulder right in our path: jump it.
    plan.jump = r.can_jump()
        && near.iter().any(|t| {
            let ds = (t.start + t.end) * 0.5;
            !t.mud
                && !t.herd
                && !t.rider
                && ds > 0.0
                && ds < r.speed * 0.35 + 1.0
                && (t.lo - 0.3..=t.hi + 0.3).contains(&r.x)
        });
    plan
}

/// A cliff close ahead: hold the line (no steering in the air) at canter
/// speed or faster. A ramp close ahead in our line: fast enough to fly.
fn take_cliffs_and_ramps(sim: &Sim, me: usize, plan: &mut Plan) {
    let r = &sim.riders[me];
    let cliff_ahead = sim
        .world
        .cliffs_near(r.s, CLIFF_LOOK_AHEAD)
        .iter()
        .any(|c| c.s > r.s);
    if cliff_ahead {
        plan.target_x = r.x.clamp(-LANE_LIMIT, LANE_LIMIT);
        plan.want = plan.want.max(CANTER_SPEED);
    }
    let ramp_ahead = sim.world.obstacles_near(r.s, 30.0).iter().any(|o| {
        o.kind == ObstacleKind::Ramp
            && signed_delta(r.s, o.s + o.length as f64) > 0.0
            && (o.x_min - 0.5..=o.x_max + 0.5).contains(&r.x)
    });
    if ramp_ahead {
        plan.want = plan.want.max(CANTER_SPEED);
    }
}

/// Everything in the way up to `look` metres ahead (and just behind):
/// rocks, mud, trees and boulders falling or down, riders on foot or much
/// slower than us (M42), and herds charging at us that we meet within
/// `herd_look` seconds (big and loud: seen from far).
fn things_ahead(sim: &Sim, me: usize, look: f32, herd_look: f32) -> Vec<Thing> {
    let r = &sim.riders[me];
    let mut near: Vec<Thing> = sim
        .world
        .obstacles_near(r.s, look)
        .into_iter()
        .filter(|o| o.blocks())
        .map(|o| {
            let (a, b) = o.span();
            let (lo, hi) = o.blocked();
            Thing {
                rider: false,
                mud: o.kind == ObstacleKind::Mud,
                herd: false,
                start: signed_delta(r.s, a),
                end: signed_delta(r.s, b),
                lo,
                hi,
            }
        })
        .collect();
    for e in &sim.entities {
        if !matches!(e.kind, EntityKind::Tree | EntityKind::Boulder)
            || hazard_phase(e) == HazardPhase::Gone
        {
            continue;
        }
        let (lo, hi, reach) = hazard_extent(e);
        let d = signed_delta(r.s, e.s);
        // A rockfall's boulders are seen all at once, not one by one as
        // they come within `look` (a gap that seems open may not be).
        if d - reach < look + ROCKFALL_SPREAD {
            near.push(Thing {
                rider: false,
                mud: false,
                herd: false,
                start: d - reach,
                end: d + reach,
                lo,
                hi,
            });
        }
    }
    // A herd charging at us, as far ahead as it would be if it stood still
    // (for the time it takes to meet it).
    for e in &sim.entities {
        if e.kind != EntityKind::Stampede || stampede_phase(e) != StampedePhase::Running {
            continue;
        }
        let (lo, hi, front, back) = stampede_extent(e);
        let closing = r.speed.max(1.0) / (r.speed.max(1.0) + STAMPEDE_SPEED);
        let (d, end) = (signed_delta(r.s, front), signed_delta(r.s, back));
        if d / (r.speed.max(1.0) + STAMPEDE_SPEED) < herd_look {
            // A wider berth than a rock's: a bend can push us in.
            near.push(Thing {
                rider: false,
                mud: false,
                herd: true,
                start: d * closing,
                end,
                lo: lo - HERD_MARGIN,
                hi: hi + HERD_MARGIN,
            });
        }
    }
    for (j, o) in sim.riders.iter().enumerate() {
        let faster = r.speed - o.speed;
        let slow = !o.is_mounted() || (o.is_grounded_rider() && faster > SLOW_BY);
        if j == me || !slow || faster <= 0.0 {
            continue;
        }
        let ds = signed_delta(r.s, o.s);
        // As far ahead as it would be if it stood still.
        let start = (ds - HORSE_LENGTH) * r.speed / faster;
        if ds > 0.0 && start < look {
            near.push(Thing {
                rider: true,
                mud: false,
                herd: false,
                start,
                end: start + 2.0 * HORSE_LENGTH,
                lo: o.x - HORSE_WIDTH * 0.5,
                hi: o.x + HORSE_WIDTH * 0.5,
            });
        }
    }
    near.retain(|t| t.end >= -0.5);
    near
}

/// The line to ride given what's in the way: within the free road it can
/// reach, preferring room past what's further ahead, as near `target_x` as
/// possible; already in the path of something close, the nearest way out
/// that doesn't cross what's right in front (through mud if need be; else
/// it holds the line, and a rock still in it gets jumped).
fn free_line(r: &Rider, near: &[Thing], target_x: f32) -> f32 {
    // Free road considering everything in view, and considering only what
    // we reach within about a second (never steer across those).
    let blocked_by = |keep: &dyn Fn(&Thing) -> bool| {
        let mut blocked: Vec<(f32, f32)> = near
            .iter()
            .filter(|t| keep(t))
            .map(|t| (t.lo - OBSTACLE_MARGIN, t.hi + OBSTACLE_MARGIN))
            .collect();
        blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
        free_spans(&blocked)
    };
    let spans = |within: f32, with_mud: bool| {
        blocked_by(&|t: &Thing| t.start < within && (with_mud || !t.mud))
    };
    let usable = |&(a, b): &(f32, f32)| b - a >= 1.0;
    let within = r.speed * 0.8 + 4.0;
    let mut free_all = spans(f32::INFINITY, true);
    let mut free_soon = spans(within, true);
    // A herd outranks the rest: with no way past everything, get out of
    // its way, and to get there ride through mud, then past rocks (jumping
    // one in the way).
    if near.iter().any(|t| t.herd) {
        if !free_all.iter().any(usable) {
            free_all = blocked_by(&|t: &Thing| t.herd);
        }
        let reaches = |soon: &[(f32, f32)]| {
            soon.iter()
                .filter(|&&(a, b)| (a..=b).contains(&r.x))
                .any(|&(a, b)| {
                    free_all
                        .iter()
                        .any(|&(lo, hi)| usable(&(lo.max(a), hi.min(b))))
                })
        };
        if !reaches(&free_soon) {
            free_soon = spans(within, false);
        }
        if !reaches(&free_soon) {
            free_soon = blocked_by(&|t: &Thing| t.herd && t.start < within);
        }
    }
    // What we reach within a third of a second: never steer across that
    // (mud we can ride through, and whatever is in our own line is what
    // we're getting out of).
    let mut close: Vec<(f32, f32)> = near
        .iter()
        .filter(|t| t.start < r.speed * 0.35 + 2.0 && !t.mud)
        .map(|t| (t.lo - OBSTACLE_MARGIN, t.hi + OBSTACLE_MARGIN))
        .filter(|&(lo, hi)| !(lo..=hi).contains(&r.x))
        .collect();
    close.sort_by(|a, b| a.0.total_cmp(&b.0));
    let now_span = free_spans(&close)
        .into_iter()
        .find(|&(a, b)| (a..=b).contains(&r.x))
        .unwrap_or((r.x, r.x));
    let here = free_soon
        .iter()
        .copied()
        .find(|&(a, b)| (a..=b).contains(&r.x));
    match here {
        Some((a, b)) => free_all
            .iter()
            .map(|&(lo, hi)| (lo.max(a), hi.min(b)))
            .filter(usable)
            .map(|(lo, hi)| target_x.clamp(lo + 0.4, hi - 0.4))
            .min_by(|p, q| (p - target_x).abs().total_cmp(&(q - target_x).abs()))
            .unwrap_or_else(|| {
                if b - a >= 0.8 {
                    target_x.clamp(a + 0.4, b - 0.4)
                } else {
                    r.x
                }
            }),
        None => {
            let free_hard = spans(r.speed * 0.8 + 4.0, false);
            let way_out = |spans: &[(f32, f32)]| {
                spans
                    .iter()
                    .map(|&(lo, hi)| (lo.max(now_span.0), hi.min(now_span.1)))
                    .filter(|&(lo, hi)| hi - lo >= 0.8)
                    .map(|(lo, hi)| r.x.clamp(lo + 0.4, hi - 0.4))
                    .min_by(|p, q| (p - r.x).abs().total_cmp(&(q - r.x).abs()))
            };
            way_out(&free_soon)
                .or_else(|| way_out(&free_hard))
                .unwrap_or(r.x)
        }
    }
}

/// Something in the way, as seen from a bot: where it starts and ends
/// ahead of us and the sideways range it blocks.
struct Thing {
    /// Someone much slower than us, or on foot: ridden around, not jumped.
    rider: bool,
    mud: bool,
    /// A herd of cattle: can't be jumped, only ridden around.
    herd: bool,
    start: f32,
    end: f32,
    lo: f32,
    hi: f32,
}

/// Free sideways stretches within the bots' lanes, given blocked ranges
/// sorted by their start.
fn free_spans(blocked: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut edge = -LANE_LIMIT;
    for &(lo, hi) in blocked {
        if lo > edge {
            out.push((edge, lo.min(LANE_LIMIT)));
        }
        edge = edge.max(hi);
    }
    if edge < LANE_LIMIT {
        out.push((edge, LANE_LIMIT));
    }
    out.retain(|&(a, b)| b > a);
    out
}

/// The sideways centre of the best speed pad or ramp up to `look` metres
/// ahead (or under us) that we can still steer onto, and how far ahead its
/// far end is.
fn bonus_ahead(sim: &Sim, me: usize, look: f32) -> Option<(f32, f32)> {
    let r = &sim.riders[me];
    sim.world
        .obstacles_near(r.s, look)
        .into_iter()
        .filter(|o| !o.blocks())
        // Measured to the far end: hold the line until we're off it (a ramp
        // launches at its lip, and a bend would push us off it otherwise).
        .map(|o| (o, signed_delta(r.s, o.s + o.length as f64)))
        .filter(|&(o, ds)| {
            let dx = (o.x() - r.settles_at(sim.dt)).abs() - (o.x_max - o.x_min) * 0.3;
            ds > 0.5 && (dx <= 0.0 || dx < steer_reach(r.speed, ds) * 0.6)
        })
        .min_by(|a, b| {
            let cost = |(o, ds): &(crate::obstacles::Obstacle, f32)| ds + (o.x() - r.x).abs() * 3.0;
            cost(a).total_cmp(&cost(b))
        })
        .map(|(o, ds)| (o.x(), ds))
}

/// The sideways position of the nearest orb that is there, ahead within
/// `look` metres and reachable on the road, and how far ahead.
fn orb_ahead(sim: &Sim, me: usize, look: f32) -> Option<(f32, f32)> {
    let r = &sim.riders[me];
    sim.world
        .orbs_near(r.s, look)
        .into_iter()
        .filter(|o| sim.orb_available(o.id))
        .map(|o| (o, signed_delta(r.s, o.s)))
        .filter(|&(_, ds)| ds > 2.0 && ds < look)
        .min_by(|a, b| {
            let cost = |(o, ds): &(crate::magic::Orb, f32)| ds + (o.x - r.x).abs() * 3.0;
            cost(a).total_cmp(&cost(b))
        })
        .map(|(o, ds)| (o.x, ds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Event, UnseatHow};
    use crate::tuning::SIDE_KICK_BEHIND;
    use crate::world::World;

    fn run_bots(sim: &mut Sim, bots: &mut [Bot], ticks: usize) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..ticks {
            let inputs: Vec<Input> = bots
                .iter_mut()
                .enumerate()
                .map(|(i, b)| b.think(sim, i))
                .collect();
            events.extend(sim.step(&inputs));
        }
        events
    }

    #[test]
    fn lone_bot_rides_five_minutes_and_hardly_ever_falls_off() {
        // Five minutes on each of 48 roads: four hours in all, as a few falls
        // can come together.
        let ride = |seed: u64| -> (usize, usize) {
            let mut sim = Sim::new(World::generate(seed), seed, 20);
            sim.add_rider_at(10.0, 0.0);
            let mut bot = Bot::new(seed);
            bot.skill = 1.0; // the strongest fall about once an hour, mostly to cattle
            let mut bots = [bot];
            let events = run_bots(&mut sim, &mut bots, 20 * 300);
            let fell = events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        Event::FellOffRoad { .. }
                            | Event::HitRock { thrown: true, .. }
                            | Event::HazardHit { thrown: true, .. }
                            | Event::FellInGap { .. }
                    )
                })
                .count();
            let herds = sim
                .world
                .stampedes_near(10.0, sim.riders[0].odometer as f32)
                .len();
            assert!(herds >= 3, "seed {seed}: {herds} herds met");
            // It rode over speed pads.
            let pads = events
                .iter()
                .filter(|e| matches!(e, Event::SpeedPad { .. }))
                .count();
            assert!(pads >= 3, "seed {seed}: {pads} pads");
            // Every cliff it reached, it flew off (and off ramps besides).
            let launches = events
                .iter()
                .filter(|e| matches!(e, Event::Launched { .. }))
                .count();
            let odo = sim.riders[0].odometer as f32;
            let passed = sim.world.cliffs_near(10.0, odo).len();
            assert!(
                launches >= passed,
                "seed {seed}: {launches} launches, {passed} cliffs"
            );
            assert!(
                sim.riders[0].odometer > 300.0 * 12.0,
                "seed {seed}: too slow"
            );
            (fell, launches - passed)
        };
        let (fell, ramps) = std::thread::scope(|scope| {
            let ride = &ride;
            let some: Vec<_> = (0..4)
                .map(|k| scope.spawn(move || (0..12).map(|n| ride(k + n * 4)).collect::<Vec<_>>()))
                .collect();
            some.into_iter()
                .flat_map(|t| t.join().unwrap())
                .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        });
        // Over rocks, mud, fallen trees, rockfalls, rain and broken
        // bridges, and past stampedes.
        assert!(fell <= 8, "{fell} falls in four hours");
        assert!(ramps >= 48, "{ramps} flights off ramps");
    }

    #[test]
    fn a_pack_of_bots_rides_on_across_chunk_edges_far_down_the_road() {
        // M16 D: start 2 km before the edge of a chunk 1,000 km out and ride
        // into the next one, picking up its orbs and flying off its cliff.
        let seed = 12;
        let mut sim = Sim::new(World::generate(seed), seed, 20);
        let edge = 334.0 * crate::world::CHUNK_LENGTH;
        for k in 0..6 {
            sim.add_rider_at(edge - 2000.0 + k as f64 * 6.0, (k % 3) as f32 * 2.5 - 2.5);
        }
        let mut bots: Vec<Bot> = (0..6).map(|k| Bot::new(40 + k)).collect();
        let events = run_bots(&mut sim, &mut bots, 20 * 240);
        let past = sim.riders.iter().filter(|r| r.s > edge + 1000.0).count();
        assert!(past >= 4, "{past} of 6 rode 1 km into the next chunk");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::SpellPicked { .. }))
        );
        assert!(events.iter().any(|e| matches!(e, Event::Launched { .. })));
    }

    #[test]
    fn bots_in_a_pack_kick_rarely_and_jump_onto_riders() {
        let mut sim = Sim::new(World::generate(3), 3, 20);
        for k in 0..8 {
            sim.add_rider_at(10.0 + k as f64 * 4.0, (k % 4) as f32 * 2.5 - 3.75);
        }
        let mut bots: Vec<Bot> = (0..8).map(Bot::new).collect();
        let events = run_bots(&mut sim, &mut bots, 20 * 120);
        let kicks = events
            .iter()
            .filter(|e| matches!(e, Event::KickStarted { .. }))
            .count();
        // Eight bots for two minutes: some kicks, but nowhere near a brawl.
        assert!((1..=40).contains(&kicks), "{kicks} kicks in 2 minutes");
        let jumps = events
            .iter()
            .filter(|e| matches!(e, Event::JumpStarted { .. }))
            .count();
        assert!(jumps >= 1, "no jumps in 2 minutes");
    }

    /// Eight bots in a pack on the road of `seed`, riding by `style` (seeds
    /// 0-7), for two minutes: their events, and the share of the time they
    /// rode in a wake with a tow charge.
    fn pack_with(seed: u64, style: Style, finish_s: f64) -> (Vec<Event>, f32) {
        let mut sim = Sim::new(World::generate(seed), seed, 20);
        for k in 0..8 {
            sim.add_rider_at(10.0 + k as f64 * 4.0, (k % 4) as f32 * 2.5 - 3.75);
        }
        let mut bots: Vec<Bot> = (0..8)
            .map(|k| Bot::horse(k, Bot::new(k).skill(), style, finish_s))
            .collect();
        let (mut events, mut towed) = (Vec::new(), 0);
        let ticks = 20 * 120;
        for _ in 0..ticks {
            events.extend(run_bots(&mut sim, &mut bots, 1));
            // Fully charged: a plain bot pulls out sooner.
            towed += sim.riders.iter().filter(|r| r.tow >= 1.0).count();
        }
        (events, towed as f32 / (ticks * 8) as f32)
    }

    #[test]
    fn a_horse_rides_by_its_strategy() {
        let kicks = |events: &[Event]| {
            let kick = |e: &&Event| matches!(e, Event::KickStarted { .. });
            events.iter().filter(kick).count()
        };
        // A plain style is the plain bot.
        let events = pack_with(3, Style::default(), 0.0).0;
        let mut sim = Sim::new(World::generate(3), 3, 20);
        for k in 0..8 {
            sim.add_rider_at(10.0 + k as f64 * 4.0, (k % 4) as f32 * 2.5 - 3.75);
        }
        let mut bots: Vec<Bot> = (0..8).map(Bot::new).collect();
        assert_eq!(events, run_bots(&mut sim, &mut bots, 20 * 120));
        // Brawlers kick far more: about twice as often over many roads (since
        // M42 a plain pack is side by side more, so it kicks more too).
        let brawl = Style {
            kicks: 10.0,
            ..Style::default()
        };
        // One road says little (a fall early on changes it all): twelve, all
        // their kicks and time in a wake.
        let packs = |style: Style, finish_s: f64| -> (usize, f32) {
            let packs: Vec<_> = std::thread::scope(|scope| {
                let packs: Vec<_> = (0..12)
                    .map(|seed| scope.spawn(move || pack_with(seed, style, finish_s)))
                    .collect();
                packs.into_iter().map(|p| p.join().unwrap()).collect()
            });
            let kicks = packs.iter().map(|(events, _)| kicks(events)).sum();
            (kicks, packs.iter().map(|(_, towed)| towed).sum())
        };
        let (plain, plain_towed) = packs(Style::default(), 0.0);
        let brawlers = packs(brawl, 0.0).0;
        assert!(
            brawlers * 2 > plain * 3,
            "brawlers {brawlers}, plain {plain}"
        );
        // Closers stay in a wake, charged, until late in the race (all
        // through two minutes of a 60 km race), then pass like the others.
        let closer = Style {
            go_at: 0.9,
            ..Style::default()
        };
        let (held, late) = (packs(closer, 60_000.0).1, packs(closer, 100.0).1);
        assert!(
            held > plain_towed * 1.2,
            "towed: held {held}, plain {plain_towed}"
        );
        assert!(late < held, "towed: late {late}, held {held}");
    }

    #[test]
    fn bot_kicks_a_rider_beside_it_only_now_and_then() {
        let mut sim = Sim::new(straight(), 5, 20);
        sim.add_rider_at(100.0, 0.0);
        sim.add_rider_at(100.0, 1.5); // riding level, in reach
        let mut bot = Bot::new(3);
        bot.aggression = 1.0;
        let mut kicks = 0;
        for _ in 0..20 * 60 {
            // Keep them side by side and both up.
            if !sim.riders[1].is_mounted() {
                let s = sim.riders[0].s;
                sim.riders[1].respawn(s, 0.0);
            }
            sim.riders[1].s = sim.riders[0].s;
            sim.riders[1].x = sim.riders[0].x + 1.5;
            sim.riders[1].speed = sim.riders[0].speed;
            let input = bot.think(&sim, 0);
            if input.buttons & Input::KICK != 0 {
                kicks += 1;
            }
            sim.step(&[input, Input::default()]);
        }
        // About 0.1 a second: 6 a minute, give or take.
        assert!((1..=15).contains(&kicks), "{kicks} kicks in a minute");
    }

    fn straight() -> World {
        World::from_segments(vec![
            crate::world::Segment {
                curve: 0.0,
                height: 0.0
            };
            4000
        ])
    }

    #[test]
    fn bot_rides_the_slipstream_up_to_a_rider_ahead() {
        let mut sim = Sim::new(straight(), 5, 20);
        sim.add_rider_at(16.0, 2.0); // the bot
        sim.add_rider_at(25.0, 0.0); // a rider ahead at full speed
        sim.riders[0].speed = GALLOP_SPEED;
        sim.riders[1].speed = GALLOP_SPEED;
        let mut bot = Bot::new(1);
        bot.aggression = 0.0;
        let (mut in_wake, mut slingshots, mut level) = (0, 0, false);
        for _ in 0..20 * 40 {
            let input = bot.think(&sim, 0);
            let events = sim.step(&[input, Input::default()]);
            if sim.wake(0) > 100 {
                in_wake += 1;
            }
            if events.contains(&Event::Slingshot {
                rider: sim.riders[0].id,
            }) {
                slingshots += 1;
            }
            let ahead = signed_delta(sim.riders[1].s, sim.riders[0].s);
            level |= ahead.abs() < SIDE_KICK_BEHIND;
        }
        // It sat in the wake, then slung itself out level with
        // them (where kicks reach) or past.
        assert!(in_wake > 30, "{in_wake}");
        assert!(slingshots >= 1, "{slingshots}");
        assert!(level);
    }

    #[test]
    fn bots_fire_slingshots_in_a_bot_only_game() {
        let mut sim = Sim::new(World::generate(3), 3, 20);
        for k in 0..8 {
            sim.add_rider_at(10.0 + k as f64 * 4.0, (k % 4) as f32 * 2.5 - 3.75);
        }
        let mut bots: Vec<Bot> = (0..8).map(Bot::new).collect();
        let events = run_bots(&mut sim, &mut bots, 20 * 120);
        let slingshots = events
            .iter()
            .filter(|e| matches!(e, Event::Slingshot { .. }))
            .count();
        assert!(slingshots >= 3, "{slingshots} slingshots in 2 minutes");
    }

    #[test]
    fn bots_pick_up_orbs_and_cast_all_five_spells() {
        let mut sim = Sim::new(World::generate(9), 9, 20);
        for k in 0..8 {
            sim.add_rider_at(10.0 + k as f64 * 5.0, (k % 4) as f32 * 2.5 - 3.75);
        }
        let mut bots: Vec<Bot> = (0..8).map(|k| Bot::new(100 + k)).collect();
        let events = run_bots(&mut sim, &mut bots, 20 * 240);
        let picked = events
            .iter()
            .filter(|e| matches!(e, Event::SpellPicked { .. }))
            .count();
        assert!(picked >= 20, "only {picked} orbs picked up in 4 minutes");
        for spell in Spell::ALL {
            let casts = events
                .iter()
                .filter(|e| matches!(e, Event::SpellCast { spell: s, .. } if *s == spell))
                .count();
            assert!(casts >= 1, "nobody cast {spell:?}");
        }
        // Their lassos got somewhere: a catch or a miss.
        assert!(events.iter().any(|e| matches!(
            e,
            Event::Unseat {
                how: UnseatHow::Lasso,
                ..
            } | Event::LassoMissed { .. }
        )));
    }

    /// On this lap the bend ends right at a broken bridge: horses pulled
    /// along by one far ahead drifted off its beam, came back 45 m before it
    /// and did it again, until a featured race ended without a finisher.
    #[test]
    fn bots_hold_the_beam_where_a_bend_ends_at_the_bridge() {
        for seed in 0..10 {
            let mut sim = Sim::new(World::laps(1003, 1), seed, 20);
            sim.add_rider_at(1140.0, 0.0);
            for k in 0..4 {
                sim.add_rider_at(1015.0 - k as f64 * 6.0, -3.0);
            }
            let mut bots: Vec<Bot> = (0..5).map(|k| Bot::new(seed * 10 + k)).collect();
            for bot in &mut bots {
                bot.skill = 1.0;
                bot.aggression = 0.0;
            }
            let events = run_bots(&mut sim, &mut bots, 20 * 12);
            let fell = |e: &&Event| matches!(e, Event::FellInGap { .. });
            assert_eq!(events.iter().filter(fell).count(), 0, "seed {seed}");
        }
    }

    #[test]
    fn same_seeds_same_game() {
        let make = || {
            let mut sim = Sim::new(World::generate(11), 11, 20);
            for k in 0..6 {
                sim.add_rider_at(k as f64 * 6.0, 0.0);
            }
            (sim, (0..6).map(Bot::new).collect::<Vec<_>>())
        };
        let (mut a, mut bots_a) = make();
        let (mut b, mut bots_b) = make();
        let ea = run_bots(&mut a, &mut bots_a, 2000);
        let eb = run_bots(&mut b, &mut bots_b, 2000);
        assert_eq!(ea, eb);
        assert_eq!(a.riders, b.riders);
    }

    #[test]
    fn bots_race_on_and_dont_wait_for_riders_behind() {
        // M16 B: a bot with a player 30 m behind keeps full speed (it used
        // to ease to a canter for them).
        let world = World::from_segments(vec![
            crate::world::Segment {
                curve: 0.0,
                height: 0.0
            };
            4000
        ]);
        let mut sim = Sim::new(world, 3, 20);
        sim.add_rider_at(10.0, 0.0); // a player, stopped
        sim.add_rider_at(40.0, 0.0);
        sim.riders[1].speed = GALLOP_SPEED;
        let mut bot = Bot::new(4);
        bot.aggression = 0.0;
        for _ in 0..20 * 10 {
            let input = bot.think(&sim, 1);
            assert_eq!(
                input.buttons & Input::BRAKE,
                0,
                "braked for the rider behind"
            );
            sim.step(&[Input::default(), input]);
        }
        assert!(sim.riders[1].speed >= GALLOP_SPEED - 0.5);
    }

    /// A lone bot of the given skill on seed `seed`'s road for 5 minutes:
    /// (metres ridden, falls).
    fn lone_ride(seed: u64, skill: f32) -> (f64, usize) {
        let mut sim = Sim::new(World::generate(seed), seed, 20);
        sim.add_rider_at(10.0, 0.0);
        let mut bot = Bot::new(seed);
        bot.skill = skill;
        let events = run_bots(&mut sim, std::slice::from_mut(&mut bot), 20 * 300);
        let falls = events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::FellOffRoad { .. }
                        | Event::HitRock { thrown: true, .. }
                        | Event::HazardHit { thrown: true, .. }
                        | Event::FellInGap { .. }
                )
            })
            .count();
        (sim.riders[0].odometer, falls)
    }

    #[test]
    fn strong_bots_ride_farther_and_weak_ones_fall_now_and_then() {
        let (mut strong_m, mut weak_m, mut weak_falls) = (0.0, 0.0, 0);
        for seed in 0..5 {
            let (m, _) = lone_ride(seed, 1.0);
            strong_m += m;
            let (m, falls) = lone_ride(seed, 0.0);
            weak_m += m;
            weak_falls += falls;
            // (M23: a herd every km adds a fall or two.)
            assert!(
                falls <= 6,
                "seed {seed}: the weakest fell {falls} times in 5 minutes"
            );
        }
        assert!(
            strong_m > weak_m * 1.04,
            "strong {strong_m:.0} m, weak {weak_m:.0} m"
        );
        assert!(weak_falls >= 1, "the weakest never fell in 25 minutes");
    }

    #[test]
    fn skills_spread_over_the_whole_range() {
        let skills: Vec<f32> = (0..200).map(|k| Bot::new(k).skill()).collect();
        assert!(skills.iter().all(|s| (0.0..=1.0).contains(s)));
        assert!(skills.iter().filter(|&&s| s < 0.25).count() > 30);
        assert!(skills.iter().filter(|&&s| s > 0.75).count() > 30);
        assert_eq!(Bot::new(9).skill(), Bot::new(9).skill());
    }

    #[test]
    fn levels_pick_from_their_range_and_medium_is_the_usual_mix() {
        let skills = |level| (0..200).map(move |k| Bot::of_level(k, level).skill());
        assert!(skills(BotLevel::Easy).all(|s| (0.0..=0.3).contains(&s)));
        assert!(skills(BotLevel::Hard).all(|s| (0.8..=1.0).contains(&s)));
        assert!(skills(BotLevel::Medium).eq((0..200).map(|k| Bot::new(k).skill())));
        for level in [BotLevel::Easy, BotLevel::Medium, BotLevel::Hard] {
            assert_eq!(BotLevel::from_name(level.name()), level);
        }
        assert_eq!(BotLevel::from_name("?"), BotLevel::Medium);
    }

    #[test]
    fn bots_pump_the_brake_for_mud_across_the_road_and_gallop_on_after() {
        use crate::obstacles::Obstacle;
        use crate::tuning::MUD_SLIP_SPEED;
        let world = straight().with_obstacles(vec![Obstacle::mud(400.0, 60.0, -9.0, 9.0)]);
        let mut sim = Sim::new(world, 1, 20);
        sim.add_rider_at(100.0, 0.0);
        sim.riders[0].speed = GALLOP_SPEED;
        let mut bot = Bot::new(1);
        bot.aggression = 0.0;
        let (mut presses, mut entry_speed, mut events) = (0, None, Vec::new());
        for _ in 0..20 * 40 {
            let input = bot.think(&sim, 0);
            if input.pressed(Input::BRAKE) {
                presses += 1;
            }
            events.extend(sim.step(&[input]));
            let r = &sim.riders[0];
            if entry_speed.is_none() && r.s >= 400.0 {
                entry_speed = Some(r.speed);
            }
        }
        // It pumped (one step at a time), got below the slip speed in time,
        // never slipped, and rode back up to full speed afterwards.
        assert!(presses >= 6, "{presses} presses");
        assert!(entry_speed.unwrap() < MUD_SLIP_SPEED, "{entry_speed:?}");
        assert!(!events.iter().any(|e| matches!(e, Event::Slipped { .. })));
        assert_eq!(sim.riders[0].speed, GALLOP_SPEED);
    }
}
