//! Quick Sorrel: a front-running horse that keeps the proven road logic,
//! dodges lassos, uses spells promptly and kicks rivals in reach.

use gallop_horse_api::*;

/// How it rides.
const BEND_SHARE: f32 = 0.91; // of full steering, the most a bend may take
const DRAFT_LOOK: f32 = 14.0; // m ahead to look for a slipstream
const SLING_AT: f32 = 0.4; // the tow charge to pull out at
const BONUS_LOOK: f32 = 55.0; // m ahead to look for pads, ramps and orbs

const LANE_LIMIT: f32 = 5.5; // stays this far in on the road
const MARGIN: f32 = 0.5; // clear of rocks and hazards
const HERD_MARGIN: f32 = 0.8; // and more of cattle
const PASS_FROM: f32 = HORSE_LENGTH + 1.5;
const SLING_FROM: f32 = 5.0;
const PASS_GAP: f32 = 1.8;
const KICK_RATE: f32 = 0.35; // chance a second when someone is in reach

/// What it remembers.
const LANE: usize = 0;
const LANE_TIMER: usize = 1;
const HELD_FOR: usize = 2;

pub fn ride(v: &View, memory: &mut Memory) -> Answer {
    if v.me.on_foot {
        return Answer::default();
    }
    memory[LANE_TIMER] -= v.dt;
    if memory[LANE_TIMER] <= 0.0 {
        memory[LANE] = v.dice[0] * 9.0 - 4.5;
        memory[LANE_TIMER] = 3.0 + v.dice[1] * 6.0;
    }

    let bend = bend_speed(v);
    let mut plan = Plan {
        x: wanted_line(v, memory[LANE]),
        speed: bend,
        jump: false,
    };
    avoid(v, &mut plan);
    let bridge = cross_bridge(v, &mut plan);

    let lead = if bridge { 0.0 } else { v.me.speed * 0.3 };
    let mut steer = v.steer_for_bend(lead) + (plan.x - v.me.settles_at) * 0.45;
    if v.me.x.abs() > ROAD_HALF_WIDTH - 1.0 {
        steer -= v.me.x.signum() * 0.6;
    }

    let too_fast = v.me.speed > bend + 1.0;
    let kick = !plan.jump
        && v.me.can_kick
        && (v.kick_target(-1.0).is_some() || v.kick_target(1.0).is_some())
        && v.dice[2] < KICK_RATE * v.dt;
    Answer {
        steer,
        kick,
        jump: plan.jump,
        cast: cast(v, &mut memory[HELD_FOR]),
        brake: (plan.speed < GALLOP_SPEED || too_fast)
            && v.brake_for(plan.speed.min(bend), 0.15),
    }
}

/// Where it means to ride: the line, the speed, and whether to jump now.
struct Plan {
    x: f32,
    speed: f32,
    jump: bool,
}

/// The fastest the bends just ahead allow.
fn bend_speed(v: &View) -> f32 {
    let mut best = GALLOP_SPEED * 2.0;
    for part in [0.0, 0.475, 0.95] {
        let ahead = v.me.speed * part;
        let push = v.road.bend_at(ahead).abs() * bend_push(v.road.rain_at(ahead));
        if push > 0.0 {
            // push · speed² = share · (base + per_speed · speed)
            let b = BEND_SHARE * STEER_PER_SPEED;
            let c = BEND_SHARE * STEER_BASE;
            let speed = (b + sqrt(b * b + 4.0 * push * c)) / (2.0 * push);
            best = best.min(speed.max(TROT_SPEED));
        }
    }
    best
}

/// An orb, pad or ramp, whichever comes first; else a slipstream (or out of
/// it, to pass); else its lane.
fn wanted_line(v: &View, lane: f32) -> f32 {
    let mut first: Option<(f32, f32)> = None;
    let mut cheapest = f32::INFINITY;
    for t in v.road.things.iter() {
        let good = matches!(t.kind, ThingKind::Pad | ThingKind::Ramp);
        let x = (t.left + t.right) * 0.5;
        let off = (x - v.me.settles_at).abs() - (t.right - t.left) * 0.3;
        let reachable = off <= 0.0 || off < steer_reach(v.me.speed, t.end) * 0.6;
        let cost = t.end + (x - v.me.x).abs() * 3.0;
        if good && t.end > 0.5 && t.start < BONUS_LOOK && reachable && cost < cheapest {
            cheapest = cost;
            first = Some((x, t.end));
        }
    }
    let mut cheapest = f32::INFINITY;
    let mut orb: Option<(f32, f32)> = None;
    for o in v.orbs.iter().filter(|_| v.me.held.is_none()) {
        let cost = o.ahead + (o.x - v.me.x).abs() * 3.0;
        if o.ahead > 2.0 && o.ahead < BONUS_LOOK && cost < cheapest {
            cheapest = cost;
            orb = Some((o.x, o.ahead));
        }
    }
    if let Some((x, ahead)) = orb {
        if first.is_none_or(|(_, bonus)| bonus >= ahead) {
            first = Some((x, ahead));
        }
    }
    if let Some((x, _)) = first {
        return x;
    }
    let towing = |o: &&Other| {
        o.riding() && o.ahead > 0.0 && o.ahead < DRAFT_LOOK && (o.x - v.me.x).abs() < 5.0
    };
    // In road order: the first one ahead is the nearest.
    let Some(o) = v.riders.iter().find(towing) else {
        return lane;
    };
    let charged = v.me.tow >= SLING_AT || v.me.slingshot > 0.0;
    if o.ahead < PASS_FROM || (charged && o.ahead <= SLING_FROM) {
        (o.x + side_to_pass(v, o) * PASS_GAP).clamp(-LANE_LIMIT, LANE_LIMIT)
    } else {
        o.x
    }
}

/// The side with more road, unless another horse is there beside us.
fn side_to_pass(v: &View, ahead: &Other) -> f32 {
    let taken = |side: f32| {
        v.riders.iter().any(|o| {
            let over = (o.x - ahead.x) * side;
            o.who != ahead.who
                && o.riding()
                && o.ahead.abs() < HORSE_LENGTH + 1.0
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

/// Something in the way, as far ahead as it would be if it stood still.
#[derive(Clone, Copy, Default)]
struct Block {
    start: f32,
    end: f32,
    left: f32,
    right: f32,
    mud: bool,
    herd: bool,
    rider: bool,
    lasso: bool,
}

type Blocks = List<Block, 48>;
type Spans = List<(f32, f32), 32>;

/// Everything in the way up to a second and a bit ahead.
fn in_the_way(v: &View) -> Blocks {
    let look = v.me.speed * 1.15 + 6.0;
    let speed = v.me.speed.max(1.0);
    let mut near = Blocks::new();
    for t in v.road.things.iter() {
        if matches!(t.kind, ThingKind::Rock | ThingKind::Mud) && t.start < look {
            near.push(Block {
                start: t.start,
                end: t.end,
                left: t.left,
                right: t.right,
                mud: t.kind == ThingKind::Mud,
                ..Block::default()
            });
        }
    }
    for h in v.hazards.iter() {
        let block = Block {
            start: h.start,
            end: h.end,
            left: h.left,
            right: h.right,
            ..Block::default()
        };
        match h.kind {
            HazardKind::Tree | HazardKind::Boulder if h.start < look + 14.0 => near.push(block),
            HazardKind::Vine if h.start < look && !h.mine && v.me.shield == 0.0 => near.push(block),
            HazardKind::Lasso if !h.mine && h.start < look && h.end > -0.5 => {
                near.push(Block {
                    lasso: true,
                    ..block
                });
            }
            // Four seconds before we meet.
            HazardKind::Cattle if h.start < 3.8 * (speed + STAMPEDE_SPEED) => near.push(Block {
                start: h.start * speed / (speed + STAMPEDE_SPEED),
                left: h.left - HERD_MARGIN,
                right: h.right + HERD_MARGIN,
                herd: true,
                ..block
            }),
            _ => {}
        }
    }
    // Riders on foot or much slower than us.
    for o in v.riders.iter() {
        let faster = v.me.speed - o.speed;
        let slow = o.on_foot || (o.riding() && faster > 8.0);
        if !slow || faster <= 0.0 || o.ahead <= 0.0 {
            continue;
        }
        let start = (o.ahead - HORSE_LENGTH) * v.me.speed / faster;
        if start < look {
            near.push(Block {
                start,
                end: start + 2.0 * HORSE_LENGTH,
                left: o.x - HORSE_WIDTH * 0.5,
                right: o.x + HORSE_WIDTH * 0.5,
                rider: true,
                ..Block::default()
            });
        }
    }
    near.iter().filter(|b| b.end >= -0.5).copied().collect()
}

/// Out of the way of what lies ahead, straight over cliffs, slowly through
/// mud, and over what can't be avoided.
fn avoid(v: &View, plan: &mut Plan) {
    if v.me.flying {
        plan.x = v.me.x;
        return;
    }
    if v.road
        .cliffs
        .iter()
        .any(|c| c.ahead > 0.0 && c.ahead < 45.0)
    {
        plan.x = v.me.x.clamp(-LANE_LIMIT, LANE_LIMIT);
        plan.speed = plan.speed.max(CANTER_SPEED);
    }
    let on_ramp = |t: &Thing| {
        t.kind == ThingKind::Ramp
            && t.start < 30.0
            && t.end > 0.0
            && (t.left - 0.5..=t.right + 0.5).contains(&v.me.x)
    };
    if v.road.things.iter().any(on_ramp) {
        plan.speed = plan.speed.max(CANTER_SPEED);
    }
    let near = in_the_way(v);
    plan.x = free_line(v, &near, plan.x);
    let speed = v.me.speed;
    let in_line = |b: &Block, margin: f32| (b.left - margin..=b.right + margin).contains(&v.me.x);
    if near
        .iter()
        .any(|b| b.mud && b.start < speed * 0.9 + 2.0 && in_line(b, 0.5))
    {
        plan.speed = plan.speed.min(MUD_SLIP_SPEED - 1.0);
    }
    plan.jump = v.me.can_jump
        && near.iter().any(|b| {
            let ahead = (b.start + b.end) * 0.5;
            !b.mud
                && !b.herd
                && !b.rider
                && !b.lasso
                && ahead > 0.0
                && ahead < speed * 0.35 + 1.0
                && in_line(b, 0.3)
        });
}

/// The free parts of the road between the blocks that count.
fn free(blocks: &Blocks, counts: impl Fn(&Block) -> bool) -> Spans {
    let mut taken: Spans = (blocks.iter())
        .filter(|b| counts(b))
        .map(|b| (b.left - MARGIN, b.right + MARGIN))
        .collect();
    taken.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut spans = Spans::new();
    let mut edge = -LANE_LIMIT;
    for &(left, right) in taken.iter() {
        if left.min(LANE_LIMIT) > edge {
            spans.push((edge, left.min(LANE_LIMIT)));
        }
        edge = edge.max(right);
    }
    if edge < LANE_LIMIT {
        spans.push((edge, LANE_LIMIT));
    }
    spans
}

fn wide(a: f32, b: f32) -> bool {
    b - a >= 1.0
}

/// The line nearest `x` with a way past everything, without crossing what is
/// right in front.
fn free_line(v: &View, blocks: &Blocks, x: f32) -> f32 {
    let me = v.me.x;
    let soon = v.me.speed * 0.8 + 4.0;
    let mut all = free(blocks, |_| true);
    let mut now = free(blocks, |b| b.start < soon);
    if blocks.iter().any(|b| b.herd) {
        // Cattle come first: through mud, then past rocks, to get out of
        // their way.
        if !all.iter().any(|s| wide(s.0, s.1)) {
            all = free(blocks, |b| b.herd);
        }
        if !reaches(&now, &all, me) {
            now = free(blocks, |b| b.start < soon && !b.mud);
        }
        if !reaches(&now, &all, me) {
            now = free(blocks, |b| b.start < soon && b.herd);
        }
    }
    if let Some(&(a, b)) = now.iter().find(|s| s.0 <= me && me <= s.1) {
        let mut best: Option<f32> = None;
        for &(left, right) in all.iter() {
            let (left, right) = (left.max(a), right.min(b));
            if wide(left, right) {
                let line = x.clamp(left + 0.4, right - 0.4);
                if best.is_none_or(|p| (line - x).abs() < (p - x).abs()) {
                    best = Some(line);
                }
            }
        }
        return best.unwrap_or(if b - a >= 0.8 {
            x.clamp(a + 0.4, b - 0.4)
        } else {
            me
        });
    }
    // In the way of something: the nearest way out that doesn't cross what we
    // reach at once.
    let at_once = |b: &Block| {
        let ours = b.left - MARGIN <= me && me <= b.right + MARGIN;
        b.start < v.me.speed * 0.35 + 2.0 && !b.mud && !ours
    };
    let close = free(blocks, at_once);
    let room = close.iter().find(|s| s.0 <= me && me <= s.1);
    let room = room.copied().unwrap_or((me, me));
    way_out(&now, room, me)
        .or_else(|| way_out(&free(blocks, |b| b.start < soon && !b.mud), room, me))
        .unwrap_or(me)
}

/// Does the free part we are in lead to a wide enough one of `all`?
fn reaches(now: &Spans, all: &Spans, me: f32) -> bool {
    let here = now.iter().find(|s| s.0 <= me && me <= s.1);
    here.is_some_and(|&(a, b)| all.iter().any(|s| wide(s.0.max(a), s.1.min(b))))
}

fn way_out(spans: &Spans, room: (f32, f32), me: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for &(left, right) in spans.iter() {
        let (left, right) = (left.max(room.0), right.min(room.1));
        if right - left >= 0.8 {
            let line = me.clamp(left + 0.4, right - 0.4);
            if best.is_none_or(|p| (line - me).abs() < (p - me).abs()) {
                best = Some(line);
            }
        }
    }
    best
}

/// A broken bridge: over the beam if we can still get there, else a jump.
fn cross_bridge(v: &View, plan: &mut Plan) -> bool {
    let Some(b) = v
        .road
        .bridges
        .iter()
        .find(|b| b.end > 0.0 && b.start < 80.0)
    else {
        return false;
    };
    let beam = (b.beam_left + b.beam_right) * 0.5;
    let on_beam = (b.beam_left + 0.2..=b.beam_right - 0.2).contains(&v.me.x);
    let reach = steer_reach(v.me.speed, b.start) * 0.5;
    plan.speed = GALLOP_SPEED;
    if on_beam || b.start <= 0.0 || (beam - v.me.settles_at).abs() < reach {
        plan.x = beam;
    } else {
        let latest = v.me.speed * JUMP_AIRTIME - (b.end - b.start) - 0.8;
        plan.jump = v.me.can_jump && b.start > 0.3 && b.start <= latest;
    }
    true
}

/// Casts the spell held when it helps, or after a sensible wait anyway.
fn cast(v: &View, held_for: &mut f32) -> bool {
    let Some(spell) = v.me.held else {
        *held_for = 0.0;
        return false;
    };
    *held_for += v.dt;
    let near = |from: f32, to: f32, aside: f32| {
        (v.riders.iter())
            .any(|o| o.riding() && (from..=to).contains(&o.ahead) && (o.x - v.me.x).abs() <= aside)
    };
    let lasso_threat = v.hazards.iter().any(|h| {
        h.kind == HazardKind::Lasso && !h.mine && h.end > -3.0 && h.start < 34.0
    });
    let straight = v.road.bend_at(v.me.speed * 0.5).abs() < 0.004
        && v.road.bend_at(v.me.speed * 1.2).abs() < 0.004;
    let clear_ahead = v.race.gap_ahead.map_or(true, |gap| gap > 35.0);
    let helps = match spell {
        Spell::Shield => v.me.shield == 0.0 && (lasso_threat || near(-3.0, 3.0, 3.0)),
        Spell::Thunder => !v.me.thunder && near(-8.0, 8.0, 4.0),
        Spell::Wind => straight && clear_ahead,
        Spell::Vine => near(-30.0, -2.0, 3.0),
        Spell::Lasso => near(1.0, 110.0, 2.0 * ROAD_HALF_WIDTH),
    };
    let urgent = spell == Spell::Shield && lasso_threat;
    let patience = if spell == Spell::Wind { 10.0 } else { 14.0 };
    urgent || (helps && v.dice[3] < 0.4) || *held_for > patience
}
