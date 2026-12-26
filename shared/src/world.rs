//! Deterministic road generation and road-distance helpers.
//!
//! The road is endless (M16 D, user: "Make the road truly endless"). It
//! starts at the start line (`s = 0`) and is built from [`Chunk`]s of
//! [`CHUNK_LENGTH`] metres, each generated on demand from the world seed and
//! the chunk's number, so any stretch can be built without the road before
//! it. A chunk is a run of pieces picked from a catalogue of designs
//! (straights, sweepers, bends, hairpins, S-bends, chicanes; hills, dips and
//! cliffs), and holds its own orbs, rocks, mud, pads, ramps, hazards and
//! billboards. Every chunk starts and ends straight and flat, so neighbours
//! always join. Positions are `f64` metres from the start line (exact to
//! well under a millimetre at 10,000 km); everything else stays `f32`.
//!
//! A race (M19) rides laps instead ([`World::laps`]): the road's first chunks
//! over and over, with positions still counting up, so nothing wraps.
//!
//! Generation only uses `+ - * /` on floats (no `sin`, `exp`, ...), so the
//! result is bit-identical on native and wasm32.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::billboards::{Billboard, generate_billboards};
use crate::hazards::{Bridge, HazardSite, Hazards, Rain, Stampede, generate_hazards};
use crate::magic::{Orb, generate_orbs};
use crate::obstacles::{Cliff, Obstacle, ObstacleKind, generate_bonuses, generate_obstacles};
use crate::regions::{RegionSpan, region, region_at};
use crate::rng::Rng;
use crate::tuning::{
    CLIFF_AT_MAX, CLIFF_AT_MIN, CLIFF_DROP_MAX, CLIFF_DROP_MIN, ROCK_HIT_HALF_WIDTH, ROCK_REACH,
};

/// Length of one road segment in metres.
pub const SEGMENT_LENGTH: f32 = 5.0;
/// Distance from the road centre to its edge, in metres (road is 14 m wide).
pub const ROAD_HALF_WIDTH: f32 = 7.0;
/// Width of the rumble strip along each road edge, in metres.
pub const RUMBLE_WIDTH: f32 = 0.9;
/// Where the grass starts: road plus rumble strip, metres from the centre.
pub const ROAD_EDGE: f32 = ROAD_HALF_WIDTH + RUMBLE_WIDTH;
/// Segments per chunk, and its length in metres (3 km: room for one cliff
/// every 2-4 km, a dozen orb rows and billboards).
pub const CHUNK_SEGMENTS: usize = 600;
pub const CHUNK_LENGTH: f64 = CHUNK_SEGMENTS as f64 * SEGMENT_LENGTH as f64;
/// Chunks farther than this from every rider are dropped from the cache
/// (they come back the same when needed).
const KEEP_CHUNKS_WITHIN: f64 = 3000.0;

/// On laps, a region's last stretch shorter than this before the end of
/// the lap (metres) goes to the region before it: too short to blend into.
const LAP_REGION_MIN: f64 = 300.0;

/// Straight, flat run at the start of every chunk (the start line sits in
/// the first one).
const START_STRAIGHT: usize = 40;
/// Tightest and gentlest curve radius in metres (was 150-700; tighter and
/// more bends, user decision, Dec 2026).
pub const MIN_RADIUS: f32 = 80.0;
const MAX_RADIUS: f32 = 450.0;
/// A single bend turns at most this far (radians, about 120°), so a tight
/// bend is a short one and the road doesn't curl back over itself.
pub const MAX_TURN: f32 = 2.1;
/// Chance a bend turns the other way from the last one: mostly S-bends, so
/// bends stay apart and the heading doesn't drift round in circles.
const SWITCH_CHANCE: f32 = 0.7;
/// Steepest hill, as rise over run (about 22%). Cliff drops are steeper.
const MAX_GRADE: f32 = 0.22;
/// Cliff pieces: flat segments before the lip, segments the drop takes,
/// straight segments needed from the piece start (approach, drop, landing).
const CLIFF_APPROACH: usize = 4;
const CLIFF_DROP_SEGMENTS: usize = 2;
const CLIFF_STRAIGHT: usize = CLIFF_APPROACH + CLIFF_DROP_SEGMENTS + 20;
/// A straight long enough for a cliff comes at least this often, segments.
const LONG_STRAIGHT_EVERY: usize = 300;
/// Longest cliff piece (approach, drop and climb back), segments.
const CLIFF_PIECE_MAX: usize = CLIFF_APPROACH + 1 + CLIFF_DROP_SEGMENTS + 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Curvature in 1/m: `1 / turn radius`. Positive bends right.
    pub curve: f32,
    /// Road height in metres at the start of the segment.
    pub height: f32,
}

const FLAT: Segment = Segment {
    curve: 0.0,
    height: 0.0,
};

/// One stretch of road and everything on it, at road positions (metres
/// from the start line).
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// Which chunk (`start / CHUNK_LENGTH`; 0 holds the start line).
    pub index: i64,
    /// Where it starts and how long it is (a test stretch may be longer).
    pub start: f64,
    segments: Vec<Segment>,
    /// The world seed (regions come from it).
    seed: u64,
    /// Magic orbs, sorted by `s` (see [`generate_orbs`]).
    pub orbs: Vec<Orb>,
    /// Cliff drops, sorted by `s` (their lips).
    pub cliffs: Vec<Cliff>,
    /// Rocks, mud, speed pads and ramps, sorted by `s` (see
    /// [`generate_obstacles`] and [`generate_bonuses`]).
    pub obstacles: Vec<Obstacle>,
    /// How far back from a position an obstacle can start and still touch it.
    reach_back: f32,
    /// Falling trees, rockfall, rain and broken bridges (see [`generate_hazards`]).
    pub hazards: Hazards,
    /// Boards beside the road, sorted by `s` (see [`generate_billboards`]).
    pub billboards: Vec<Billboard>,
    /// How far down the road it was moved from where it was generated
    /// (whole laps of a race, else 0).
    moved: f64,
}

impl Chunk {
    /// Chunk `index` of the world with this seed. Chunks before the start
    /// line are straight, flat and empty.
    pub fn generate(seed: u64, index: i64) -> Self {
        let start = index as f64 * CHUNK_LENGTH;
        if index < 0 {
            return Self::plain(seed, index, start, vec![FLAT; CHUNK_SEGMENTS]);
        }
        let salt = chunk_salt(seed, index);
        let mut rng = Rng::new(salt);
        let n = CHUNK_SEGMENTS;
        let cliff_at = (rng.range(CLIFF_AT_MIN, CLIFF_AT_MAX) / SEGMENT_LENGTH) as usize;
        let (curves, cliff) = generate_curves(&mut rng, n, cliff_at);
        let (heights, cliffs) = generate_heights(&mut rng, n, cliff);
        let segments = curves
            .into_iter()
            .zip(heights)
            .map(|(curve, height)| Segment { curve, height })
            .collect();
        let mut chunk = Self::plain(seed, index, start, segments);
        chunk.cliffs = cliffs
            .into_iter()
            .map(|(at, drop)| Cliff {
                s: start + (at as f32 * SEGMENT_LENGTH) as f64,
                drop,
            })
            .collect();
        chunk.orbs = generate_orbs(seed, start, chunk.end());
        let mut obstacles = generate_obstacles(salt, &chunk);
        chunk.hazards = generate_hazards(salt, &chunk, &obstacles);
        for (k, site) in chunk.hazards.sites.iter_mut().enumerate() {
            site.id = site_id(index, k);
        }
        for (k, herd) in chunk.hazards.stampedes.iter_mut().enumerate() {
            herd.id = site_id(index, HERD_IDS_FROM + k);
        }
        chunk.billboards = generate_billboards(seed, &chunk);
        obstacles.extend(generate_bonuses(salt, &chunk, &obstacles));
        chunk.set_obstacles(obstacles);
        chunk
    }

    /// Road only, nothing on it.
    fn plain(seed: u64, index: i64, start: f64, segments: Vec<Segment>) -> Self {
        Self {
            index,
            start,
            segments,
            seed,
            orbs: Vec::new(),
            cliffs: Vec::new(),
            obstacles: Vec::new(),
            reach_back: ROCK_REACH,
            hazards: Hazards::default(),
            billboards: Vec::new(),
            moved: 0.0,
        }
    }

    /// The same stretch ridden again on a later lap: as chunk `index`, lap
    /// `lap` of `lap_chunks`. Ids of what can be taken or go off (orbs,
    /// hazard sites) are the lap's own; billboards keep their slots.
    fn on_lap(mut self, index: i64, lap: i64, lap_chunks: i64) -> Self {
        let by = (lap * lap_chunks) as f64 * CHUNK_LENGTH;
        self.index = index;
        self.moved = by;
        self.start += by;
        for orb in &mut self.orbs {
            orb.id += (lap * lap_chunks) as u32 * ORB_IDS_PER_CHUNK;
            orb.s += by;
        }
        for cliff in &mut self.cliffs {
            cliff.s += by;
        }
        for obstacle in &mut self.obstacles {
            obstacle.s += by;
        }
        for (k, site) in self.hazards.sites.iter_mut().enumerate() {
            site.id = site_id(index, k);
            site.s += by;
        }
        for (k, herd) in self.hazards.stampedes.iter_mut().enumerate() {
            herd.id = site_id(index, HERD_IDS_FROM + k);
            herd.s += by;
        }
        for bridge in &mut self.hazards.bridges {
            bridge.s += by;
        }
        for rain in &mut self.hazards.rain {
            rain.s += by;
        }
        for board in &mut self.billboards {
            board.s += by;
        }
        self
    }

    fn set_obstacles(&mut self, mut obstacles: Vec<Obstacle>) {
        obstacles.sort_by(|a, b| a.s.total_cmp(&b.s));
        self.reach_back = obstacles.iter().map(|o| o.length).fold(0.0, f32::max) + ROCK_REACH;
        self.obstacles = obstacles;
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Where the chunk ends (the next one starts).
    pub fn end(&self) -> f64 {
        self.start + self.segments.len() as f64 * SEGMENT_LENGTH as f64
    }

    /// The region at `s` (regions run across chunks; see `regions.rs`).
    pub fn region_at(&self, s: f64) -> RegionSpan {
        region_at(self.seed, s - self.moved)
    }

    /// Hill crests: segment starts higher than the one before and at least
    /// as high as the one after, as road positions.
    pub fn crests(&self) -> Vec<f64> {
        let n = self.segments.len();
        let h = |k: usize| self.segments.get(k).map_or(0.0, |s| s.height);
        (1..n)
            .filter(|&i| h(i) > h(i - 1) && h(i) >= h(i + 1))
            .map(|i| self.start + (i as f32 * SEGMENT_LENGTH) as f64)
            .collect()
    }

    /// Segment index within the chunk for `s` (clamped to the chunk).
    fn local_index(&self, s: f64) -> usize {
        let i = ((s - self.start) / SEGMENT_LENGTH as f64).floor();
        (i.max(0.0) as usize).min(self.segments.len() - 1)
    }

    /// Obstacles that may touch `from..=to`, by binary search.
    fn obstacles_in(&self, from: f64, to: f64, out: &mut Vec<Obstacle>) {
        let first = self
            .obstacles
            .partition_point(|o| o.s < from - self.reach_back as f64);
        for o in &self.obstacles[first..] {
            if o.s - ROCK_REACH as f64 > to {
                break;
            }
            if o.span().1 >= from {
                out.push(*o);
            }
        }
    }
}

/// The random stream salt for chunk `index`.
fn chunk_salt(seed: u64, index: i64) -> u64 {
    seed ^ (index as u64)
        .wrapping_add(1)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Herds of cattle number their ids from here within a chunk (after its
/// hazard sites).
const HERD_IDS_FROM: usize = 2048;

/// A hazard site's id: its chunk and its place in it (unique along the road).
fn site_id(chunk: i64, k: usize) -> u32 {
    ((chunk as u32) << 12) | (k as u32 & 0xFFF)
}

/// More than a chunk has orbs, so every lap's orbs get ids of their own.
const ORB_IDS_PER_CHUNK: u32 = 1024;
/// More than a chunk has regions (on laps, region numbers are the lap's own).
const REGIONS_PER_CHUNK: u64 = 4;

/// Where chunks come from.
#[derive(Debug, Clone)]
enum Source {
    /// Generated from the seed, chunk by chunk.
    Seeded,
    /// A race track: this many chunks of the seed, over and over.
    Laps(i64),
    /// A hand-made stretch from the start line (tests, tools); past its
    /// end the road runs on straight and flat at its last height, empty.
    Fixed(Arc<Chunk>),
}

/// The endless road. Lookups take road positions (metres from the start
/// line) and build the chunks they need, keeping them in a cache.
#[derive(Debug, Clone)]
pub struct World {
    seed: u64,
    source: Source,
    cache: RefCell<BTreeMap<i64, Arc<Chunk>>>,
}

impl World {
    /// The endless road for `seed`.
    pub fn generate(seed: u64) -> Self {
        Self {
            seed,
            source: Source::Seeded,
            cache: RefCell::new(BTreeMap::new()),
        }
    }

    /// A race track: laps of the first `lap_chunks` chunks of this seed's
    /// road. Positions keep counting up, lap after lap.
    pub fn laps(seed: u64, lap_chunks: u32) -> Self {
        Self {
            source: Source::Laps(lap_chunks.max(1) as i64),
            ..Self::generate(seed)
        }
    }

    /// Length of a lap in metres (`None`: the endless road).
    pub fn lap_length(&self) -> Option<f64> {
        match self.source {
            Source::Laps(n) => Some(n as f64 * CHUNK_LENGTH),
            _ => None,
        }
    }

    /// A road of exactly these segments from the start line, nothing on it
    /// (for tests and tools); past them it runs on straight, flat and empty.
    pub fn from_segments(segments: Vec<Segment>) -> Self {
        assert!(!segments.is_empty(), "world needs at least one segment");
        Self::from_chunk(Chunk::plain(0, 0, 0.0, segments))
    }

    /// A road made of this one stretch from the start line (see
    /// [`World::from_segments`]): e.g. a generated chunk with some of what's
    /// on it removed, for tests.
    pub fn from_chunk(mut chunk: Chunk) -> Self {
        chunk.index = 0;
        chunk.start = 0.0;
        Self {
            seed: chunk.seed,
            source: Source::Fixed(Arc::new(chunk)),
            cache: RefCell::new(BTreeMap::new()),
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    fn fixed_mut(&mut self) -> &mut Chunk {
        match &mut self.source {
            Source::Fixed(c) => Arc::make_mut(c),
            _ => panic!("only a hand-made world can be changed"),
        }
    }

    /// The same world with these rocks, mud, pads and ramps instead (tests).
    pub fn with_obstacles(mut self, obstacles: Vec<Obstacle>) -> Self {
        self.fixed_mut().set_obstacles(obstacles);
        self
    }

    /// Adds a cliff whose lip is at the start of segment `at`: the road
    /// drops `drop` metres over two segments and stays down (for tests).
    pub fn with_cliff(mut self, at: usize, drop: f32) -> Self {
        let chunk = self.fixed_mut();
        let base = chunk.segments[at].height;
        for (k, seg) in chunk.segments.iter_mut().enumerate().skip(at + 1) {
            seg.height = base - if k == at + 1 { drop * 0.5 } else { drop };
        }
        chunk.cliffs.push(Cliff {
            s: (at as f32 * SEGMENT_LENGTH) as f64,
            drop,
        });
        self
    }

    /// The same world with these orbs instead (for tests).
    pub fn with_orbs(mut self, orbs: Vec<Orb>) -> Self {
        self.fixed_mut().orbs = orbs;
        self
    }

    /// The same world with these hazards instead (for tests).
    pub fn with_hazards(mut self, hazards: Hazards) -> Self {
        self.fixed_mut().hazards = hazards;
        self
    }

    /// Which chunk holds `s`.
    pub fn chunk_index(&self, s: f64) -> i64 {
        match &self.source {
            Source::Fixed(c) if s >= 0.0 && s < c.end() => 0,
            Source::Fixed(c) if s >= c.end() => 1,
            Source::Fixed(_) => -1,
            _ => (s / CHUNK_LENGTH).floor() as i64,
        }
    }

    /// Chunk `index` (built, or taken from the cache). For a hand-made
    /// world, 0 is the stretch and anything else is empty road.
    pub fn chunk(&self, index: i64) -> Arc<Chunk> {
        if let Source::Fixed(c) = &self.source {
            return if index == 0 {
                c.clone()
            } else {
                let height = c.segments.last().map_or(0.0, |s| s.height);
                let start = if index > 0 { c.end() } else { -CHUNK_LENGTH };
                let flat = Segment {
                    curve: 0.0,
                    height: if index > 0 { height } else { 0.0 },
                };
                Arc::new(Chunk::plain(self.seed, index, start, vec![flat; 1]))
            };
        }
        if let Some(c) = self.cache.borrow().get(&index) {
            return c.clone();
        }
        let c = Arc::new(match self.source {
            Source::Laps(n) if index >= n => {
                Chunk::generate(self.seed, index % n).on_lap(index, index / n, n)
            }
            _ => Chunk::generate(self.seed, index),
        });
        self.cache.borrow_mut().insert(index, c.clone());
        c
    }

    /// The chunks covering `from..=to`, in order.
    fn chunks_over(&self, from: f64, to: f64) -> Vec<Arc<Chunk>> {
        let (a, b) = (self.chunk_index(from), self.chunk_index(to));
        (a..=b).map(|k| self.chunk(k)).collect()
    }

    /// Drops cached chunks that no position in `near` is within
    /// [`KEEP_CHUNKS_WITHIN`] of (they are built again if needed).
    pub fn keep_near(&self, near: impl IntoIterator<Item = f64>) {
        let mut wanted: Vec<i64> = Vec::new();
        for s in near {
            let a = self.chunk_index(s - KEEP_CHUNKS_WITHIN);
            let b = self.chunk_index(s + KEEP_CHUNKS_WITHIN);
            wanted.extend(a..=b);
        }
        self.cache.borrow_mut().retain(|k, _| wanted.contains(k));
    }

    /// The segment holding `s` and the one after it.
    fn segment_pair(&self, s: f64) -> (Segment, Segment, f32) {
        let c = self.chunk(self.chunk_index(s));
        let i = c.local_index(s);
        let t = ((s - c.start) as f32 - i as f32 * SEGMENT_LENGTH) / SEGMENT_LENGTH;
        let next = match c.segments.get(i + 1) {
            Some(seg) => *seg,
            None => {
                let after = self.chunk(c.index + 1);
                after.segments[0]
            }
        };
        (c.segments[i], next, t.clamp(0.0, 1.0))
    }

    /// Segment `i` counted from the start line (for drawing the road).
    pub fn segment(&self, i: i64) -> Segment {
        let s = (i as f64 + 0.5) * SEGMENT_LENGTH as f64;
        self.segment_pair(s).0
    }

    /// Road curvature at `s`, linearly interpolated between segment starts
    /// (so a bend's push builds and fades smoothly, not in 5 m steps).
    pub fn curve_at(&self, s: f64) -> f32 {
        let (a, b, t) = self.segment_pair(s);
        a.curve + (b.curve - a.curve) * t
    }

    /// Road height at `s`, linearly interpolated between segment starts.
    pub fn height_at(&self, s: f64) -> f32 {
        let (a, b, t) = self.segment_pair(s);
        a.height + (b.height - a.height) * t
    }

    /// The region at `s`. On laps, the same ones come round every lap,
    /// cut off at its end, with numbers of their own.
    pub fn region_at(&self, s: f64) -> RegionSpan {
        let (Source::Laps(n), Some(length)) = (&self.source, self.lap_length()) else {
            return region_at(self.seed, s);
        };
        let lap = (s / length).floor().max(0.0);
        let mut r = region_at(self.seed, (s - lap * length).min(length - LAP_REGION_MIN));
        if r.start + r.length as f64 > length - LAP_REGION_MIN {
            r.length = (length - r.start) as f32;
        }
        r.start += lap * length;
        r.index += lap as u64 * *n as u64 * REGIONS_PER_CHUNK;
        r
    }

    /// The regions overlapping `from..to`, in road order.
    pub fn regions_between(&self, from: f64, to: f64) -> Vec<RegionSpan> {
        let mut out = vec![self.region_at(from)];
        loop {
            let last = out[out.len() - 1];
            let end = last.start + last.length as f64;
            if end >= to {
                return out;
            }
            out.push(match self.source {
                // Half a metre in: `length` is rounded to f32.
                Source::Laps(_) => self.region_at(end + 0.5),
                _ => region(self.seed, last.index + 1),
            });
        }
    }

    /// The place name of region `index` (see [`RegionSpan::index`]).
    pub fn region_name(&self, index: u64) -> &'static str {
        let index = match self.source {
            Source::Laps(n) => index % (n as u64 * REGIONS_PER_CHUNK),
            _ => index,
        };
        region(self.seed, index).name()
    }

    /// Rocks, mud, pads and ramps that may touch `from..from + span`
    /// (`span` ≥ 0 and short).
    pub fn obstacles_near(&self, from: f64, span: f32) -> Vec<Obstacle> {
        let to = from + span as f64;
        let mut out = Vec::new();
        for c in self.chunks_over(from - ROCK_REACH as f64, to + ROCK_REACH as f64) {
            c.obstacles_in(from, to, &mut out);
        }
        out
    }

    /// Orbs from `from` to `from + span` (either way round).
    pub fn orbs_near(&self, from: f64, span: f32) -> Vec<Orb> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| c.orbs.iter().filter(|o| o.s >= a && o.s <= b).copied())
            .collect()
    }

    /// Cliff lips from `from` to `from + span`.
    pub fn cliffs_near(&self, from: f64, span: f32) -> Vec<Cliff> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| c.cliffs.iter().filter(|x| x.s >= a && x.s <= b).copied())
            .collect()
    }

    /// Hazard sites from `from` to `from + span`.
    pub fn sites_near(&self, from: f64, span: f32) -> Vec<HazardSite> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| {
                c.hazards
                    .sites
                    .iter()
                    .filter(|x| x.s >= a && x.s <= b)
                    .copied()
            })
            .collect()
    }

    /// Herds of cattle grazing from `from` to `from + span`.
    pub fn stampedes_near(&self, from: f64, span: f32) -> Vec<Stampede> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| {
                c.hazards
                    .stampedes
                    .iter()
                    .filter(|x| x.s >= a && x.s <= b)
                    .copied()
            })
            .collect()
    }

    /// Broken bridges whose span touches `from..from + span`.
    pub fn bridges_near(&self, from: f64, span: f32) -> Vec<Bridge> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| {
                c.hazards
                    .bridges
                    .iter()
                    .filter(|x| x.s + x.length as f64 >= a && x.s <= b)
                    .copied()
            })
            .collect()
    }

    /// Rain stretches touching `from..from + span`.
    pub fn rain_near(&self, from: f64, span: f32) -> Vec<Rain> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| {
                c.hazards
                    .rain
                    .iter()
                    .filter(|x| x.s + x.length as f64 >= a && x.s <= b)
                    .copied()
            })
            .collect()
    }

    /// Billboards from `from` to `from + span`.
    pub fn billboards_near(&self, from: f64, span: f32) -> Vec<Billboard> {
        let (a, b) = ordered(from, from + span as f64);
        self.chunks_over(a, b)
            .iter()
            .flat_map(|c| {
                c.billboards
                    .iter()
                    .filter(|x| x.s >= a && x.s <= b)
                    .copied()
            })
            .collect()
    }

    /// Is (`s`, `x`) over the hole of a broken bridge (anywhere across the
    /// river but on the beam)?
    pub fn gap_at(&self, s: f64, x: f32) -> bool {
        self.bridges_near(s, 0.0).iter().any(|b| {
            s >= b.s && s <= b.s + b.length as f64 && !(b.beam_min..=b.beam_max).contains(&x)
        })
    }

    /// The broken bridge whose hole starts within `ahead` metres in front of
    /// `s` (or that we're over), and how far ahead its hole starts.
    pub fn bridge_ahead(&self, s: f64, ahead: f32) -> Option<(Bridge, f32)> {
        self.bridges_near(s, ahead)
            .into_iter()
            .map(|b| (b, signed_delta(s, b.s)))
            .find(|&(b, d)| d > -b.length && d < ahead)
    }

    /// Is it raining at `s`?
    pub fn rain_at(&self, s: f64) -> bool {
        self.rain_near(s, 0.0)
            .iter()
            .any(|r| s >= r.s && s < r.s + r.length as f64)
    }

    /// Is (`s`, `x`) in a mud patch?
    pub fn mud_at(&self, s: f64, x: f32) -> bool {
        self.obstacles_near(s, 0.0).iter().any(|o| {
            o.kind == ObstacleKind::Mud
                && s >= o.s
                && s <= o.s + o.length as f64
                && (o.x_min..=o.x_max).contains(&x)
        })
    }

    /// Did a rider moving from `from` to `to` at sideways `x` run into a rock?
    pub fn rock_hit(&self, from: f64, to: f64, x: f32) -> bool {
        let (a, b) = ordered(from, to);
        self.obstacles_near(a, (b - a) as f32).iter().any(|o| {
            o.kind == ObstacleKind::Rock
                && passed(from, to, o.s, ROCK_REACH)
                && (x - o.x()).abs() <= ROCK_HIT_HALF_WIDTH
        })
    }

    /// Is (`s`, `x`) on a speed pad?
    pub fn pad_at(&self, s: f64, x: f32) -> bool {
        self.obstacles_near(s, 0.0).iter().any(|o| {
            o.kind == ObstacleKind::Pad
                && s >= o.s
                && s <= o.s + o.length as f64
                && (o.x_min..=o.x_max).contains(&x)
        })
    }

    /// The ramp whose lip a rider moving forward from `from` to `to` at
    /// sideways `x` rode off.
    pub fn ramp_crossed(&self, from: f64, to: f64, x: f32) -> Option<Obstacle> {
        let moved = signed_delta(from, to);
        self.obstacles_near(from, moved.max(0.0))
            .into_iter()
            .find(|o| {
                let d = signed_delta(from, o.s + o.length as f64);
                o.kind == ObstacleKind::Ramp
                    && (o.x_min..=o.x_max).contains(&x)
                    && d > 0.0
                    && d <= moved
            })
    }

    /// The cliff whose lip a rider moving forward from `from` to `to` crossed.
    pub fn cliff_crossed(&self, from: f64, to: f64) -> Option<Cliff> {
        let moved = signed_delta(from, to);
        if moved <= 0.0 {
            return None;
        }
        self.cliffs_near(from, moved).into_iter().find(|c| {
            let d = signed_delta(from, c.s);
            d > 0.0 && d <= moved
        })
    }
}

fn ordered(a: f64, b: f64) -> (f64, f64) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Did something moving from `from` to `to` (road positions, one tick
/// apart) pass within `reach` along of position `at`?
pub fn passed(from: f64, to: f64, at: f64, reach: f32) -> bool {
    let moved = signed_delta(from, to);
    let d = signed_delta(from, at);
    d >= moved.min(0.0) - reach && d <= moved.max(0.0) + reach
}

/// Signed distance along the road from `from` to `to`, metres (positive:
/// `to` is ahead). Exact for nearby positions however far down the road.
pub fn signed_delta(from: f64, to: f64) -> f32 {
    (to - from) as f32
}

/// The bend designs a stretch of road is put together from (user: "generated
/// randomly from known designs"), with how often each comes up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Design {
    /// 100-600 m straight.
    Straight,
    /// A long, gentle bend (300-450 m radius).
    Sweeper,
    /// An ordinary bend (150-300 m).
    Bend,
    /// A tight bend (80-150 m), short so it turns at most ~120°.
    Hairpin,
    /// Two bends the opposite way, one after the other (120-300 m).
    SBend,
    /// Two short, sharp opposite flicks (80-120 m).
    Chicane,
}

const DESIGNS: [(Design, u32); 6] = [
    (Design::Straight, 15),
    (Design::Sweeper, 20),
    (Design::Bend, 28),
    (Design::Hairpin, 15),
    (Design::SBend, 13),
    (Design::Chicane, 9),
];

fn pick_design(rng: &mut Rng) -> Design {
    let total: u32 = DESIGNS.iter().map(|d| d.1).sum();
    let mut r = rng.range_usize(0, total as usize - 1) as u32;
    for (d, w) in DESIGNS {
        if r < w {
            return d;
        }
        r -= w;
    }
    Design::Straight
}

/// One bend piece: curvature `sign / radius`, `min..=max` segments long but
/// no longer than [`MAX_TURN`] allows (the plateau holds full curvature
/// over about 3/4 of the piece).
fn bend_piece(
    rng: &mut Rng,
    sign: f32,
    radius: (f32, f32),
    len: (usize, usize),
    remaining: usize,
) -> (f32, usize) {
    let k = sign / rng.range(radius.0, radius.1);
    let longest = (MAX_TURN / (k.abs() * SEGMENT_LENGTH * 0.75)) as usize;
    let max = len.1.min(longest).max(len.0);
    (k, piece_length(rng, len.0, max, remaining))
}

/// Curves for one chunk: a run of designs (each one or two pieces), every
/// piece easing in, holding and easing out, so the chunk starts and ends
/// straight. A long straight comes at least every [`LONG_STRAIGHT_EVERY`]
/// segments, and one for the cliff after the piece in progress at segment
/// `cliff_at`. Returns the curves and where the cliff's straight starts (if
/// there was room).
fn generate_curves(rng: &mut Rng, n: usize, cliff_at: usize) -> (Vec<f32>, Option<usize>) {
    let mut out = vec![0.0; START_STRAIGHT.min(n)];
    let mut since_straight = 0;
    let mut last_sign = 1.0;
    let mut cliff = None;
    while out.len() < n {
        let remaining = n - out.len();
        let cliff_due = cliff.is_none() && out.len() >= cliff_at;
        if cliff_due && out.len() + CLIFF_PIECE_MAX + 30 <= n {
            cliff = Some(out.len());
        }
        let design = if since_straight >= LONG_STRAIGHT_EVERY || cliff == Some(out.len()) {
            None // a long straight is due
        } else {
            Some(pick_design(rng))
        };
        let next_sign = |rng: &mut Rng, last: f32| {
            if rng.chance(SWITCH_CHANCE) {
                -last
            } else {
                last
            }
        };
        let mut pieces: Vec<(f32, usize)> = Vec::new();
        match design {
            None => pieces.push((0.0, piece_length(rng, CLIFF_STRAIGHT + 10, 120, remaining))),
            Some(Design::Straight) => pieces.push((0.0, piece_length(rng, 20, 120, remaining))),
            Some(Design::Sweeper) => {
                let sign = next_sign(rng, last_sign);
                pieces.push(bend_piece(
                    rng,
                    sign,
                    (300.0, MAX_RADIUS),
                    (40, 80),
                    remaining,
                ));
            }
            Some(Design::Bend) => {
                let sign = next_sign(rng, last_sign);
                pieces.push(bend_piece(rng, sign, (150.0, 300.0), (16, 70), remaining));
            }
            Some(Design::Hairpin) => {
                let sign = next_sign(rng, last_sign);
                pieces.push(bend_piece(
                    rng,
                    sign,
                    (MIN_RADIUS, 150.0),
                    (16, 60),
                    remaining,
                ));
            }
            Some(Design::SBend | Design::Chicane) => {
                let (radius, len) = if design == Some(Design::SBend) {
                    ((120.0, 300.0), (16, 50))
                } else {
                    ((MIN_RADIUS, 120.0), (12, 20))
                };
                let sign = next_sign(rng, last_sign);
                let first = bend_piece(rng, sign, radius, len, remaining);
                pieces.push(first);
                if remaining > first.1 {
                    pieces.push(bend_piece(rng, -sign, radius, len, remaining - first.1));
                }
            }
        }
        for (k, len) in pieces {
            if k != 0.0 {
                last_sign = k.signum();
            }
            since_straight = if k == 0.0 && len >= CLIFF_STRAIGHT + 10 {
                0
            } else {
                since_straight + len
            };
            for j in 0..len {
                let t = (j as f32 + 0.5) / len as f32;
                out.push(k * plateau(t));
            }
        }
    }
    out.truncate(n);
    (out, cliff)
}

/// Heights for one chunk: flat stretches and hills (or dips) that rise and
/// return to zero, so chunks always meet at height 0, and at `cliff` (the
/// start of a long straight) a cliff: a flat lip, a sudden drop and a
/// gentle climb back to zero. Returns the heights and the cliffs as
/// (segment of the lip, drop).
fn generate_heights(
    rng: &mut Rng,
    n: usize,
    cliff: Option<usize>,
) -> (Vec<f32>, Vec<(usize, f32)>) {
    let mut out = vec![0.0; START_STRAIGHT.min(n)];
    let mut cliffs = Vec::new();
    while out.len() < n {
        let p = out.len();
        // Hill pieces before the cliff are cut to end there (flat road if
        // too short).
        let spot = cliff.filter(|&q| q >= p && cliffs.is_empty());
        if spot == Some(p) {
            let drop = rng.range(CLIFF_DROP_MIN, CLIFF_DROP_MAX);
            let climb = rng.range_usize(
                30,
                CLIFF_PIECE_MAX - CLIFF_APPROACH - 1 - CLIFF_DROP_SEGMENTS,
            );
            out.extend(std::iter::repeat_n(0.0, CLIFF_APPROACH + 1));
            out.push(-drop * 0.5);
            out.push(-drop);
            for j in 1..=climb {
                let t = j as f32 / climb as f32;
                out.push(-drop * (1.0 - t * t * (3.0 - 2.0 * t)));
            }
            cliffs.push((p + CLIFF_APPROACH, drop));
            continue;
        }
        let limit = spot.unwrap_or(n);
        if limit - p < 30 {
            out.resize(limit, 0.0);
            continue;
        }
        let len = piece_length(rng, 30, 160, limit - p);
        let amplitude = if rng.chance(0.35) {
            0.0
        } else {
            // The bump's steepest slope is ~1.54 * amplitude / half-length.
            let max_amp = MAX_GRADE * len as f32 * SEGMENT_LENGTH / 3.08;
            let sign = if rng.chance(0.6) { 1.0 } else { -1.0 };
            sign * rng.range(0.3, 1.0) * max_amp.min(40.0)
        };
        for j in 0..len {
            out.push(amplitude * bump(j as f32 / len as f32));
        }
    }
    (out, cliffs)
}

/// Random piece length in `[min, max]` segments. A piece that would leave
/// less than `min` segments before the chunk end takes the rest instead, so
/// the last piece is never cut short (it must ease back to zero there).
fn piece_length(rng: &mut Rng, min: usize, max: usize, remaining: usize) -> usize {
    let len = rng.range_usize(min, max.max(min));
    if len + min > remaining {
        remaining
    } else {
        len
    }
}

/// 0 → 1 → 0 over `t` in `[0, 1]`, with zero slope at both ends.
fn bump(t: f32) -> f32 {
    16.0 * t * t * (1.0 - t) * (1.0 - t)
}

/// Eases 0 → 1 over the first quarter, holds, eases 1 → 0 over the last quarter.
pub fn plateau(t: f32) -> f32 {
    let edge = (t.min(1.0 - t) / 0.25).clamp(0.0, 1.0);
    edge * edge * (3.0 - 2.0 * edge) // smoothstep
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The segments of chunks `0..count`, in order.
    fn road(seed: u64, count: i64) -> Vec<Segment> {
        let w = World::generate(seed);
        (0..count)
            .flat_map(|k| w.chunk(k).segments().to_vec())
            .collect()
    }

    /// The cliffs of chunks `0..count`, in order.
    fn cliffs(seed: u64, count: i64) -> Vec<Cliff> {
        let w = World::generate(seed);
        (0..count).flat_map(|k| w.chunk(k).cliffs.clone()).collect()
    }

    #[test]
    fn same_seed_same_road_and_seeds_differ() {
        assert_eq!(road(1234, 3), road(1234, 3));
        assert_ne!(road(1, 3), road(2, 3));
    }

    #[test]
    fn a_chunk_built_alone_matches_one_built_after_the_others() {
        // Random access: chunk 5 doesn't depend on what came before.
        let a = World::generate(77);
        for k in 0..6 {
            a.chunk(k);
        }
        let b = World::generate(77);
        assert_eq!(*a.chunk(5), *b.chunk(5));
        assert_eq!(Chunk::generate(77, 5), *b.chunk(5));
    }

    #[test]
    fn chunks_start_and_end_straight_and_flat() {
        let w = World::generate(9);
        for k in 0..40 {
            let c = w.chunk(k);
            let segs = c.segments();
            assert_eq!(segs.len(), CHUNK_SEGMENTS);
            for s in &segs[..START_STRAIGHT] {
                assert_eq!(*s, FLAT, "chunk {k} start");
            }
            let last = segs.last().unwrap();
            assert!(
                last.curve.abs() < 0.2 / MIN_RADIUS,
                "chunk {k}: curve at the end"
            );
            assert!(last.height.abs() < 0.5, "chunk {k}: height at the end");
            // Heights meet across the edge.
            let edge = c.end();
            assert!((w.height_at(edge - 0.01) - w.height_at(edge)).abs() < 0.5);
        }
    }

    #[test]
    fn has_curves_and_hills_within_limits() {
        let segs = road(99, 7);
        assert!(
            segs.iter().any(|s| s.curve > 0.5 / MAX_RADIUS),
            "no right bends"
        );
        assert!(
            segs.iter().any(|s| s.curve < -0.5 / MAX_RADIUS),
            "no left bends"
        );
        assert!(segs.iter().any(|s| s.height > 5.0), "no hills");
        for s in &segs {
            assert!(s.curve.abs() <= 1.0 / MIN_RADIUS + 1e-6);
            assert!(s.height.abs() <= 40.0 + 1e-3);
        }
        let drops: Vec<usize> = cliffs(99, 7)
            .iter()
            .map(|c| (c.s / SEGMENT_LENGTH as f64) as usize)
            .collect();
        for (i, pair) in segs.windows(2).enumerate() {
            let grade = (pair[1].height - pair[0].height).abs() / SEGMENT_LENGTH;
            let cliff = drops.iter().any(|&d| i == d || i == d + 1);
            assert!(
                cliff || grade <= MAX_GRADE + 0.01,
                "grade {grade} too steep at {i}"
            );
        }
    }

    #[test]
    fn bends_are_frequent_some_tight_and_every_design_shows_up() {
        for seed in [1, 7, 99, 1234] {
            let segs = road(seed, 7); // 21 km
            // A bend starts where the road goes from straight (or the other
            // way) into a curve.
            let bends = segs
                .windows(2)
                .filter(|p| p[1].curve != 0.0 && p[0].curve * p[1].curve <= 0.0)
                .count();
            assert!(
                bends >= 35,
                "seed {seed}: {bends} bends in 21 km (was ~22 in 20)"
            );
            assert!(
                segs.iter().any(|s| s.curve.abs() > 1.0 / 100.0),
                "seed {seed}: no tight bends"
            );
        }
        let mut rng = Rng::new(5);
        let picked: Vec<Design> = (0..500).map(|_| pick_design(&mut rng)).collect();
        for (d, _) in DESIGNS {
            assert!(picked.contains(&d), "{d:?} never picked");
        }
    }

    #[test]
    fn cliffs_drop_on_straight_road_every_few_km_across_chunk_edges() {
        for seed in 0..20 {
            let w = World::generate(seed);
            let all = cliffs(seed, 7);
            assert_eq!(all.len(), 7, "seed {seed}: one cliff per chunk");
            for c in &all {
                assert!((CLIFF_DROP_MIN..=CLIFF_DROP_MAX).contains(&c.drop));
                let before = w.height_at(c.s - 1.0);
                let after = w.height_at(c.s + 2.0 * SEGMENT_LENGTH as f64);
                assert!((before - after - c.drop).abs() < 1e-3, "seed {seed}");
                for k in -20..=100 {
                    assert_eq!(
                        w.curve_at(c.s + k as f64),
                        0.0,
                        "seed {seed}: bend at cliff"
                    );
                }
            }
            for pair in all.windows(2) {
                let gap = (pair[1].s - pair[0].s) as f32;
                assert!((1900.0..=4100.0).contains(&gap), "seed {seed}: {gap}");
            }
        }
    }

    #[test]
    fn obstacle_lookups() {
        let w = World::from_segments(vec![FLAT; 100]).with_obstacles(vec![
            Obstacle::rock(100.0, 2.0),
            Obstacle::mud(200.0, 20.0, -3.0, 1.0),
            Obstacle::pad(300.0, 0.0),
            Obstacle::ramp(400.0, 2.0),
        ]);
        assert!(w.rock_hit(99.0, 100.2, 2.5));
        assert!(!w.rock_hit(99.0, 100.2, 4.0));
        assert!(!w.rock_hit(90.0, 98.0, 2.0));
        assert!(w.mud_at(210.0, 0.0) && !w.mud_at(210.0, 2.0) && !w.mud_at(225.0, 0.0));
        assert!(w.pad_at(302.0, 1.0) && !w.pad_at(302.0, 1.5) && !w.pad_at(306.0, 0.0));
        // Leaving the ramp's lip (at 404 m) within its width.
        assert!(w.ramp_crossed(403.5, 404.5, 2.5).is_some());
        assert!(w.ramp_crossed(403.5, 404.5, 0.0).is_none());
        assert!(w.ramp_crossed(400.5, 403.5, 2.0).is_none());
        let w = w.with_cliff(60, 6.0);
        assert_eq!(w.cliff_crossed(299.0, 301.0).map(|c| c.drop), Some(6.0));
        assert!(w.cliff_crossed(301.0, 303.0).is_none());
        // Past the hand-made stretch: straight, at its last height, empty.
        assert_eq!(w.curve_at(5_000.0), 0.0);
        assert_eq!(w.height_at(5_000.0), -6.0);
        assert!(w.obstacles_near(4_000.0, 100.0).is_empty());
    }

    #[test]
    fn lookups_work_far_down_the_road() {
        let w = World::generate(3);
        let far = 10_000_000.0; // 10,000 km
        let k = w.chunk_index(far);
        assert_eq!(k, (far / CHUNK_LENGTH) as i64);
        let c = w.chunk(k);
        let i = 123;
        let s = c.start + (i as f32 * SEGMENT_LENGTH) as f64;
        assert_eq!(w.curve_at(s), c.segments()[i].curve);
        // Between segment starts the curvature blends from one to the next.
        let (a, b) = (c.segments()[i].curve, c.segments()[i + 1].curve);
        let mid = w.curve_at(s + (SEGMENT_LENGTH / 2.0) as f64);
        assert!((mid - (a + b) / 2.0).abs() < 1e-6);
        // Positions a millimetre apart are still told apart.
        assert!(signed_delta(far, far + 0.001) > 0.0009);
        assert!(passed(far, far + 1.0, far + 0.5, 0.0));
        // Before the start line: straight and flat.
        assert_eq!(w.curve_at(-50.0), 0.0);
        assert_eq!(w.height_at(-50.0), 0.0);
    }

    #[test]
    fn every_lap_is_the_same_road_with_ids_of_its_own() {
        for (seed, chunks) in [(5, 1), (6, 2), (7, 4)] {
            let w = World::laps(seed, chunks);
            let length = w.lap_length().unwrap();
            assert_eq!(length, chunks as f64 * 3000.0);
            let n = chunks as i64;
            let mut orb_ids = std::collections::BTreeSet::new();
            let mut site_ids = std::collections::BTreeSet::new();
            for k in 0..n {
                // The first lap is the endless road's start.
                assert_eq!(*w.chunk(k), Chunk::generate(seed, k));
            }
            for lap in 0..4 {
                let by = lap as f64 * length;
                for k in 0..n {
                    let (first, again) = (w.chunk(k), w.chunk(lap * n + k));
                    assert_eq!(first.segments(), again.segments());
                    assert_eq!(again.start, first.start + by);
                    let at = |list: &[Obstacle]| list.iter().map(|o| o.s).collect::<Vec<_>>();
                    for (a, b) in at(&first.obstacles).iter().zip(at(&again.obstacles)) {
                        assert!((a + by - b).abs() < 1e-6);
                    }
                    assert_eq!(first.obstacles.len(), again.obstacles.len());
                    assert_eq!(first.orbs.len(), again.orbs.len());
                    assert_eq!(first.hazards.bridges.len(), again.hazards.bridges.len());
                    for o in &again.orbs {
                        assert!(o.s >= again.start && o.s < again.end());
                        assert!(orb_ids.insert(o.id), "orb {} twice", o.id);
                    }
                    for site in &again.hazards.sites {
                        assert!(site_ids.insert(site.id), "site {} twice", site.id);
                    }
                    for (a, b) in first.billboards.iter().zip(&again.billboards) {
                        assert_eq!(a.slot, b.slot);
                    }
                }
                // Laps join up straight and level.
                let seam = by + length;
                assert!((w.height_at(seam - 0.01) - w.height_at(seam)).abs() < 0.5);
                assert_eq!(w.curve_at(seam + 1.0), 0.0);
            }
        }
    }

    #[test]
    fn regions_come_round_every_lap_and_cover_it() {
        for seed in 0..50 {
            for chunks in 1..=4 {
                let w = World::laps(seed, chunks);
                let length = w.lap_length().unwrap();
                let spans = w.regions_between(0.0, 3.0 * length - 1.0);
                let mut at = 0.0;
                for r in &spans {
                    assert!((r.start - at).abs() < 0.01, "seed {seed}: gap at {at}");
                    assert!(r.length >= LAP_REGION_MIN as f32 - 0.1);
                    at = r.start + r.length as f64;
                    let mid = r.start + r.length as f64 / 2.0;
                    assert_eq!(w.region_at(mid), *r);
                    assert_eq!(w.region_name(r.index), r.name());
                    let next = w.region_at(mid + length);
                    assert_eq!((next.region, next.name), (r.region, r.name));
                    assert_ne!(next.index, r.index);
                }
                assert!((at - 3.0 * length).abs() < 0.01);
            }
        }
    }

    #[test]
    fn the_cache_drops_chunks_nobody_is_near() {
        let w = World::generate(4);
        for k in 0..10 {
            w.chunk(k);
        }
        w.keep_near([4.0 * CHUNK_LENGTH + 10.0]);
        let kept: Vec<i64> = w.cache.borrow().keys().copied().collect();
        assert_eq!(kept, vec![3, 4, 5]);
        // A dropped chunk comes back the same.
        assert_eq!(*w.chunk(0), Chunk::generate(4, 0));
    }

    #[test]
    fn lookups_across_a_chunk_edge_see_both_sides() {
        let w = World::generate(11);
        let edge = CHUNK_LENGTH * 2.0;
        let before = w.orbs_near(edge - 2000.0, 2000.0).len();
        let after = w.orbs_near(edge, 2000.0).len();
        let both = w.orbs_near(edge - 2000.0, 4000.0).len();
        assert_eq!(both, before + after);
    }
}
