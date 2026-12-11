//! Rocks and mud on the road, and the speed pads and ramps between them,
//! placed from the world seed, and the rules for where they may go (see
//! [`generate_obstacles`] and [`generate_bonuses`]). Cliffs are part of the
//! road's height profile (see `world.rs`); their positions are listed here
//! as [`Cliff`]s.

use crate::rng::Rng;
use crate::tuning::*;
use crate::world::{Chunk, ROAD_HALF_WIDTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObstacleKind {
    Rock,
    Mud,
    /// Speed pad: a boost for riding over it.
    Pad,
    /// Ramp: launches you into the air from its lip at `s + length`.
    Ramp,
}

/// A rock (centred at `s`, `length` 0), or a mud patch, speed pad or ramp
/// (from `s` to `s + length`), covering `x_min..x_max` sideways. `s` is a
/// road position (metres from the start line). Never spans a chunk edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    pub kind: ObstacleKind,
    pub s: f64,
    pub length: f32,
    pub x_min: f32,
    pub x_max: f32,
}

impl Obstacle {
    pub fn rock(s: f64, x: f32) -> Self {
        Self {
            kind: ObstacleKind::Rock,
            s,
            length: 0.0,
            x_min: x - ROCK_HALF_WIDTH,
            x_max: x + ROCK_HALF_WIDTH,
        }
    }

    pub fn mud(s: f64, length: f32, x_min: f32, x_max: f32) -> Self {
        Self {
            kind: ObstacleKind::Mud,
            s,
            length,
            x_min,
            x_max,
        }
    }

    pub fn pad(s: f64, x: f32) -> Self {
        Self {
            kind: ObstacleKind::Pad,
            s,
            length: PAD_LENGTH,
            x_min: x - PAD_WIDTH * 0.5,
            x_max: x + PAD_WIDTH * 0.5,
        }
    }

    pub fn ramp(s: f64, x: f32) -> Self {
        Self {
            kind: ObstacleKind::Ramp,
            s,
            length: RAMP_LENGTH,
            x_min: x - RAMP_WIDTH * 0.5,
            x_max: x + RAMP_WIDTH * 0.5,
        }
    }

    /// Rocks and mud get in the way; pads and ramps are there to be used.
    pub fn blocks(&self) -> bool {
        matches!(self.kind, ObstacleKind::Rock | ObstacleKind::Mud)
    }

    /// Sideways centre.
    pub fn x(&self) -> f32 {
        (self.x_min + self.x_max) * 0.5
    }

    /// The stretch of road it affects (rocks: their reach).
    pub fn span(&self) -> (f64, f64) {
        match self.kind {
            ObstacleKind::Rock => (self.s - ROCK_REACH as f64, self.s + ROCK_REACH as f64),
            _ => (self.s, self.s + self.length as f64),
        }
    }

    /// The sideways range a rider must stay out of to pass untouched.
    pub fn blocked(&self) -> (f32, f32) {
        match self.kind {
            ObstacleKind::Rock => (
                self.x() - ROCK_HIT_HALF_WIDTH,
                self.x() + ROCK_HIT_HALF_WIDTH,
            ),
            _ => (self.x_min, self.x_max),
        }
    }
}

/// A cliff drop: the lip at road position `s`, the road `drop` metres lower
/// two segments later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cliff {
    pub s: f64,
    pub drop: f32,
}

/// The widest free gap across the road (`±ROAD_HALF_WIDTH`) left by these
/// blocked sideways ranges.
pub fn widest_gap(blocked: &mut [(f32, f32)]) -> f32 {
    blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut edge = -ROAD_HALF_WIDTH;
    let mut best: f32 = 0.0;
    for &(lo, hi) in blocked.iter() {
        best = best.max(lo - edge);
        edge = edge.max(hi);
    }
    best.max(ROAD_HALF_WIDTH - edge)
}

/// The stretches of a chunk kept free of rocks, mud, pads and ramps: after
/// hill crests, around orb rows and cliffs.
fn kept_clear(chunk: &Chunk, crest_before: f64) -> Vec<(f64, f64)> {
    let mut forbidden: Vec<(f64, f64)> = Vec::new();
    for c in chunk.crests() {
        forbidden.push((c - crest_before, c + CREST_CLEAR as f64));
    }
    for o in &chunk.orbs {
        forbidden.push((o.s - ORB_CLEAR as f64, o.s + ORB_CLEAR as f64));
    }
    for c in &chunk.cliffs {
        forbidden.push((
            c.s - CLIFF_CLEAR_BEFORE as f64,
            c.s + CLIFF_CLEAR_AFTER as f64,
        ));
    }
    forbidden
}

/// Places rocks and mud for `seed` on a chunk whose road, cliffs and orbs
/// are already built. Calm stretches alternate with busy ones; nothing goes
/// in the chunk's first [`START_CLEAR`] metres, within [`CREST_CLEAR`] after
/// a hill crest, near orb rows or cliffs, or across the chunk's end; and
/// wherever there are obstacles at least [`CLEAR_LINE`] metres of road stay
/// free.
pub fn generate_obstacles(seed: u64, chunk: &Chunk) -> Vec<Obstacle> {
    let mut rng = Rng::new(seed ^ 0x0B57_AC1E_5EED);
    let (start, end) = (chunk.start + START_CLEAR as f64, chunk.end());
    let forbidden = kept_clear(chunk, 0.0);
    let allowed = |from: f64, to: f64| {
        from >= start && to < end && forbidden.iter().all(|&(lo, hi)| to < lo || from > hi)
    };

    let mut out: Vec<Obstacle> = Vec::new();
    let mut s = start;
    loop {
        s += rng.range(CALM_MIN, CALM_MAX) as f64;
        let busy_end = s + rng.range(BUSY_MIN, BUSY_MAX) as f64;
        if s >= end {
            break;
        }
        while s < busy_end && s < end {
            let rock = rng.chance(ROCK_SHARE);
            for _ in 0..5 {
                let candidate = if rock {
                    let x = rng.range(-ROAD_HALF_WIDTH + 1.0, ROAD_HALF_WIDTH - 1.0);
                    Obstacle::rock(s, x)
                } else {
                    let len = rng.range(MUD_LENGTH_MIN, MUD_LENGTH_MAX);
                    let width = rng.range(MUD_WIDTH_MIN, MUD_WIDTH_MAX);
                    let x_min = rng.range(-ROAD_HALF_WIDTH, ROAD_HALF_WIDTH - width);
                    Obstacle::mud(s, len, x_min, x_min + width)
                };
                let (from, to) = candidate.span();
                if !allowed(from, to) {
                    continue;
                }
                // Everything sharing part of this stretch, plus the
                // candidate, must leave a clear line.
                let mut blocked: Vec<(f32, f32)> = out
                    .iter()
                    .filter(|o| {
                        let (a, b) = o.span();
                        b >= from && a <= to
                    })
                    .map(|o| o.blocked())
                    .collect();
                blocked.push(candidate.blocked());
                if widest_gap(&mut blocked) >= CLEAR_LINE {
                    out.push(candidate);
                    break;
                }
            }
            s += rng.range(OBSTACLE_GAP_MIN, OBSTACLE_GAP_MAX) as f64;
        }
    }
    out.sort_by(|a, b| a.s.total_cmp(&b.s));
    out
}

/// Places speed pads and ramps for `seed` in the calm gaps between the
/// rocks and mud already placed: one every [`BONUS_GAP_MIN`]..
/// [`BONUS_GAP_MAX`] metres, [`RAMP_SHARE`] of them ramps, each
/// [`BONUS_CLEAR`] metres from rocks and mud (a ramp also needs
/// [`RAMP_RUNOUT`] metres free after it to land in), and kept out of the
/// same places as obstacles and away from bridges and hazard sites. Its
/// own random stream, so rocks and mud stay where they were.
pub fn generate_bonuses(seed: u64, chunk: &Chunk, obstacles: &[Obstacle]) -> Vec<Obstacle> {
    let mut rng = Rng::new(seed ^ 0x0B00_57ED);
    let (start, end) = (chunk.start + START_CLEAR as f64, chunk.end());
    let mut forbidden = kept_clear(chunk, 0.0);
    for o in obstacles {
        let (a, b) = o.span();
        forbidden.push((a - BONUS_CLEAR as f64, b + BONUS_CLEAR as f64));
    }
    for b in &chunk.hazards.bridges {
        forbidden.push((
            b.s - BRIDGE_CLEAR_BEFORE as f64,
            b.s + (b.length + BRIDGE_CLEAR_AFTER) as f64,
        ));
    }
    for h in &chunk.hazards.sites {
        forbidden.push((
            h.s - HAZARD_CLEAR as f64,
            h.s + (ROCKFALL_SPREAD + HAZARD_CLEAR) as f64,
        ));
    }
    let allowed = |from: f64, to: f64| {
        from >= start && to < end && forbidden.iter().all(|&(lo, hi)| to < lo || from > hi)
    };
    let lane = ROAD_HALF_WIDTH - 2.5;
    let mut out = Vec::new();
    let mut s = start + rng.range(0.0, BONUS_GAP_MAX) as f64;
    while s < end {
        let x = rng.range(-lane, lane);
        let candidate = if rng.chance(RAMP_SHARE) {
            Obstacle::ramp(s, x)
        } else {
            Obstacle::pad(s, x)
        };
        let (from, to) = candidate.span();
        let runout = if candidate.kind == ObstacleKind::Ramp {
            RAMP_RUNOUT as f64
        } else {
            0.0
        };
        if allowed(from, to + runout) {
            out.push(candidate);
            s += rng.range(BONUS_GAP_MIN, BONUS_GAP_MAX) as f64;
        } else {
            s += 10.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widest_gap_measures_free_road() {
        assert_eq!(widest_gap(&mut []), 2.0 * ROAD_HALF_WIDTH);
        assert_eq!(widest_gap(&mut [(-7.0, 0.0)]), 7.0);
        assert_eq!(widest_gap(&mut [(1.0, 2.0), (-7.0, -1.0)]), 5.0);
        assert_eq!(widest_gap(&mut [(-8.0, 8.0)]), 0.0);
    }

    #[test]
    fn obstacles_are_deterministic_and_follow_the_rules() {
        assert_eq!(
            Chunk::generate(4, 2).obstacles,
            Chunk::generate(4, 2).obstacles
        );
        for seed in 0..10 {
            for k in 0..7 {
                let c = Chunk::generate(seed, k);
                let rocks = c
                    .obstacles
                    .iter()
                    .filter(|o| o.kind == ObstacleKind::Rock)
                    .count();
                let mud = c
                    .obstacles
                    .iter()
                    .filter(|o| o.kind == ObstacleKind::Mud)
                    .count();
                assert!(
                    rocks > 3 && mud > 1,
                    "seed {seed} chunk {k}: {rocks} rocks, {mud} mud"
                );
                let crests = c.crests();
                for o in &c.obstacles {
                    let (from, to) = o.span();
                    if o.blocks() {
                        assert!(
                            from >= c.start + START_CLEAR as f64 && to < c.end(),
                            "seed {seed}: {o:?}"
                        );
                    }
                    assert!(
                        o.x_min >= -ROAD_HALF_WIDTH - 1e-3 && o.x_max <= ROAD_HALF_WIDTH + 1e-3
                    );
                    for &cr in &crests {
                        assert!(
                            to < cr || from > cr + CREST_CLEAR as f64,
                            "seed {seed}: after crest"
                        );
                    }
                    for orb in &c.orbs {
                        assert!(to < orb.s - ORB_CLEAR as f64 || from > orb.s + ORB_CLEAR as f64);
                    }
                    for cl in &c.cliffs {
                        assert!(
                            to < cl.s - CLIFF_CLEAR_BEFORE as f64
                                || from > cl.s + CLIFF_CLEAR_AFTER as f64
                        );
                    }
                }
                // A clear line everywhere (sampled every half metre).
                let mut s = c.start;
                while s < c.end() {
                    let mut blocked: Vec<(f32, f32)> = c
                        .obstacles
                        .iter()
                        .filter(|o| {
                            let (a, b) = o.span();
                            o.blocks() && (a..=b).contains(&s)
                        })
                        .map(|o| o.blocked())
                        .collect();
                    assert!(widest_gap(&mut blocked) >= CLEAR_LINE, "seed {seed} at {s}");
                    s += 0.5;
                }
            }
        }
    }

    #[test]
    fn pads_and_ramps_sit_in_calm_road_with_room_to_land() {
        for seed in 0..10 {
            let (mut pads, mut ramps) = (0, 0);
            for k in 0..7 {
                let c = Chunk::generate(seed, k);
                for b in c.obstacles.iter().filter(|o| !o.blocks()) {
                    let (from, mut to) = b.span();
                    assert!(b.x_min >= -ROAD_HALF_WIDTH && b.x_max <= ROAD_HALF_WIDTH);
                    if b.kind == ObstacleKind::Ramp {
                        ramps += 1;
                        to += RAMP_RUNOUT as f64;
                    } else {
                        pads += 1;
                    }
                    assert!(to < c.end(), "seed {seed}: runs past the chunk");
                    for o in c.obstacles.iter().filter(|o| o.blocks()) {
                        let (a, e) = o.span();
                        assert!(
                            to < a - BONUS_CLEAR as f64 || from > e + BONUS_CLEAR as f64,
                            "seed {seed}: {b:?} near {o:?}"
                        );
                    }
                    for cl in &c.cliffs {
                        assert!(
                            to < cl.s - CLIFF_CLEAR_BEFORE as f64
                                || from > cl.s + CLIFF_CLEAR_AFTER as f64
                        );
                    }
                }
            }
            assert!(
                pads >= 30 && ramps >= 8,
                "seed {seed}: {pads} pads, {ramps} ramps in 21 km"
            );
        }
    }
}
