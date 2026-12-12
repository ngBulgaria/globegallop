//! Hazards (M15 C), placed from the world seed: trees and rockfall sites
//! beside the road that go off as riders come near (see `sim.rs` for what
//! happens then), rain stretches where bends push harder, broken
//! bridges with a hole to jump or a narrow beam to ride (see `rider.rs`),
//! and herds of cattle that stampede down the road against the riders (M23).

use serde::{Deserialize, Serialize};

use crate::obstacles::Obstacle;
use crate::regions::Region;
use crate::rng::Rng;
use crate::tuning::*;
use crate::world::{Chunk, ROAD_EDGE, ROAD_HALF_WIDTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HazardKind {
    /// A tree that falls across the road from one side.
    Tree,
    /// Boulders tumbling down onto a stretch of road.
    Rockfall,
    /// A herd of cattle charging down the road (M23).
    Stampede,
}

/// Where a tree stands or rocks come down, and how close a rider must come
/// to set it off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HazardSite {
    /// Unique along the road (its chunk and place in it), for the sim's
    /// re-arm timers.
    pub id: u32,
    pub kind: HazardKind,
    pub s: f64,
    /// -1 left, +1 right: where the tree stands (or the rocks come from).
    pub side: f32,
    pub trigger: f32,
}

impl HazardSite {
    /// Sideways position of a tree's root.
    pub fn root_x(&self) -> f32 {
        self.side * (ROAD_EDGE + TREE_ROOT_OUT)
    }

    /// The sideways range a fallen tree covers.
    pub fn trunk_span(&self) -> (f32, f32) {
        let root = self.root_x();
        let tip = root - self.side * TREE_LENGTH;
        (root.min(tip), root.max(tip))
    }
}

/// A broken bridge: the hole runs from `s` to `s + length` across the whole
/// river except the beam (`beam_min..beam_max`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bridge {
    pub s: f64,
    pub length: f32,
    pub beam_min: f32,
    pub beam_max: f32,
}

impl Bridge {
    /// The stretch the deck (and the river under it) covers.
    pub fn deck(&self) -> (f64, f64) {
        (
            self.s - BRIDGE_DECK as f64,
            self.s + (self.length + BRIDGE_DECK) as f64,
        )
    }

    pub fn beam_x(&self) -> f32 {
        (self.beam_min + self.beam_max) * 0.5
    }
}

/// Where a herd of cattle grazes beside the road (on `side`), ready to
/// stampede down it against the riders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stampede {
    /// Unique along the road, like a hazard site's.
    pub id: u32,
    /// Where the herd's front starts running from.
    pub s: f64,
    /// -1 left, +1 right: the side of the road the herd runs on.
    pub side: f32,
    /// Covers two thirds of the road (else half).
    pub wide: bool,
    /// How close before it a mounted rider sets it off.
    pub trigger: f32,
}

impl Stampede {
    /// The middle of the road the running herd covers (an entity's `x`).
    pub fn x(&self) -> f32 {
        let width = if self.wide { 2.0 / 3.0 } else { 0.5 } * 2.0 * ROAD_HALF_WIDTH;
        self.side * (ROAD_HALF_WIDTH - width * 0.5)
    }
}

/// The sideways range a running herd centred at `x` on the road covers:
/// from its side's road edge (rumble strip included) to as far in again
/// as it is from the centre line.
pub fn stampede_band(x: f32) -> (f32, f32) {
    let inner = x - (ROAD_HALF_WIDTH - x.abs()) * x.signum();
    let outer = ROAD_EDGE * x.signum();
    (inner.min(outer), inner.max(outer))
}

/// A stretch of road where it rains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rain {
    pub s: f64,
    pub length: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hazards {
    pub sites: Vec<HazardSite>,
    pub bridges: Vec<Bridge>,
    pub rain: Vec<Rain>,
    pub stampedes: Vec<Stampede>,
}

/// Places hazards for `seed` on a chunk whose road, cliffs, orbs and rocks
/// and mud are built (none across the chunk's ends): bridges first (each needs a long clear run-up), then
/// tree and rockfall sites by region, kept clear of obstacles, crests, orb
/// rows, cliffs and bridges; rain anywhere but the desert. Its own random
/// stream, so nothing placed before moves.
pub fn generate_hazards(seed: u64, chunk: &Chunk, obstacles: &[Obstacle]) -> Hazards {
    let mut rng = Rng::new(seed ^ 0x4A2A_4D05);
    let (start, end) = (chunk.start + START_CLEAR as f64, chunk.end());
    let mut forbidden: Vec<(f64, f64)> = Vec::new();
    for c in chunk.crests() {
        forbidden.push((c - 10.0, c + CREST_CLEAR as f64));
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
    let blocked: Vec<(f64, f64)> = obstacles.iter().map(|o| o.span()).collect();
    let free = |forbidden: &[(f64, f64)], from: f64, to: f64, clear: f64| {
        from >= start
            && to < end
            && forbidden.iter().all(|&(lo, hi)| to < lo || from > hi)
            && blocked
                .iter()
                .all(|&(lo, hi)| to < lo - clear || from > hi + clear)
    };

    // Bridges: look for room every so often.
    let mut bridges = Vec::new();
    let mut s = start + rng.range(0.0, BRIDGE_SPACING_MAX - BRIDGE_SPACING_MIN) as f64;
    while s < end {
        let gap = rng.range(GAP_LENGTH_MIN, GAP_LENGTH_MAX);
        let mut at = s;
        while at < s + 600.0
            && !free(
                &forbidden,
                at - BRIDGE_CLEAR_BEFORE as f64,
                at + (gap + BRIDGE_CLEAR_AFTER) as f64,
                0.0,
            )
        {
            at += 10.0;
        }
        if at < s + 600.0 {
            let beam = rng.range(-ROAD_HALF_WIDTH + 2.0, ROAD_HALF_WIDTH - 2.0 - BEAM_WIDTH);
            bridges.push(Bridge {
                s: at,
                length: gap,
                beam_min: beam,
                beam_max: beam + BEAM_WIDTH,
            });
            forbidden.push((
                at - BRIDGE_CLEAR_BEFORE as f64,
                at + (gap + BRIDGE_CLEAR_AFTER) as f64,
            ));
            s = at;
        }
        s += rng.range(BRIDGE_SPACING_MIN, BRIDGE_SPACING_MAX) as f64;
    }

    // Trees and rockfall, by region (snow and the old city, with its
    // crumbling walls, have both).
    let mut sites = Vec::new();
    let mut s = start + rng.range(0.0, TREE_SPACING_MAX) as f64;
    while s < end {
        let kind = match chunk.region_at(s).region {
            Region::Desert => HazardKind::Rockfall,
            Region::Snow | Region::OldCity if rng.chance(0.5) => HazardKind::Rockfall,
            _ => HazardKind::Tree,
        };
        if free(
            &forbidden,
            s - 10.0,
            s + (ROCKFALL_SPREAD + 10.0) as f64,
            HAZARD_CLEAR as f64,
        ) {
            sites.push(HazardSite {
                id: 0, // set by the chunk
                kind,
                s,
                side: if rng.chance(0.5) { -1.0 } else { 1.0 },
                trigger: rng.range(HAZARD_TRIGGER_MIN, HAZARD_TRIGGER_MAX),
            });
            s += match kind {
                HazardKind::Rockfall => rng.range(ROCKFALL_SPACING_MIN, ROCKFALL_SPACING_MAX),
                _ => rng.range(TREE_SPACING_MIN, TREE_SPACING_MAX),
            } as f64;
        } else {
            s += 15.0;
        }
    }

    // Rain, never in the desert (checked every 25 m).
    let mut rain = Vec::new();
    let mut s = start + rng.range(0.0, RAIN_SPACING_MIN) as f64;
    while s < end {
        let len = rng.range(RAIN_LENGTH_MIN, RAIN_LENGTH_MAX);
        let mut k = s;
        let mut dry = true;
        while k <= s + len as f64 && dry {
            dry = k < end && chunk.region_at(k).region != Region::Desert;
            k += 25.0;
        }
        if dry && s + (len as f64) < end {
            rain.push(Rain { s, length: len });
            s += (len + rng.range(RAIN_SPACING_MIN, RAIN_SPACING_MAX)) as f64;
        } else {
            s += 200.0;
        }
    }

    let stampedes = generate_stampedes(seed, chunk, &bridges);
    Hazards {
        sites,
        bridges,
        rain,
        stampedes,
    }
}

/// Herds of cattle on a chunk, one every [`STAMPEDE_SPACING_MIN`]-
/// [`STAMPEDE_SPACING_MAX`] metres, where the whole stretch they run down
/// (and a little more, and 108 m after them) stays on the chunk, past its
/// start and clear of cliffs and broken bridges. Their own random stream: nothing else moves.
fn generate_stampedes(seed: u64, chunk: &Chunk, bridges: &[Bridge]) -> Vec<Stampede> {
    let mut rng = Rng::new(seed ^ 0x57A3_9EDE);
    let run = (STAMPEDE_SPEED * (STAMPEDE_RUN_TIME + STAMPEDE_LEAVE_TIME)) as f64;
    let (start, end) = (chunk.start + START_CLEAR as f64, chunk.end());
    let mut forbidden: Vec<(f64, f64)> = bridges.iter().map(|b| b.deck()).collect();
    for c in &chunk.cliffs {
        forbidden.push((c.s - 20.0, c.s + 20.0));
    }
    let free = |from: f64, to: f64| {
        from >= start && to < end && forbidden.iter().all(|&(lo, hi)| to < lo || from > hi)
    };
    let mut out = Vec::new();
    let mut s = start + run + 20.0 + rng.range(0.0, STAMPEDE_SPACING_MIN) as f64;
    while s < end {
        // Room after it too: a rider lining up for a bridge's beam or
        // holding the line for a cliff can't ride around a herd.
        let after = (STAMPEDE_DEPTH + BRIDGE_CLEAR_BEFORE + 20.0) as f64;
        if free(s - run - 20.0, s + after) {
            out.push(Stampede {
                id: 0, // set by the chunk
                s,
                side: if rng.chance(0.5) { -1.0 } else { 1.0 },
                wide: rng.chance(STAMPEDE_WIDE_CHANCE),
                trigger: rng.range(STAMPEDE_TRIGGER_MIN, STAMPEDE_TRIGGER_MAX),
            });
            s += rng.range(STAMPEDE_SPACING_MIN, STAMPEDE_SPACING_MAX) as f64;
        } else {
            s += 20.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_herd_covers_half_or_two_thirds_of_the_road_from_its_side() {
        let herd = |side, wide| Stampede {
            id: 0,
            s: 0.0,
            side,
            wide,
            trigger: 80.0,
        };
        let (lo, hi) = stampede_band(herd(1.0, false).x());
        assert_eq!((lo, hi), (0.0, ROAD_EDGE));
        let (lo, hi) = stampede_band(herd(-1.0, true).x());
        assert!((hi - (-ROAD_HALF_WIDTH + 2.0 * ROAD_HALF_WIDTH * 2.0 / 3.0)).abs() < 1e-5);
        assert_eq!(lo, -ROAD_EDGE);
        // A free line of a third of the road (4.7 m) stays on the other side.
        assert!(ROAD_HALF_WIDTH - hi > 4.6);
    }

    #[test]
    fn hazards_are_deterministic_and_keep_their_distance() {
        assert_eq!(Chunk::generate(4, 1).hazards, Chunk::generate(4, 1).hazards);
        for seed in 0..10 {
            let (mut bridges, mut sites, mut rain, mut trees) = (0, 0, 0, 0);
            let mut ids = Vec::new();
            for k in 0..7 {
                let c = Chunk::generate(seed, k);
                let h = &c.hazards;
                bridges += h.bridges.len();
                sites += h.sites.len();
                rain += h.rain.len();
                for b in &h.bridges {
                    assert!(b.beam_min >= -ROAD_HALF_WIDTH && b.beam_max <= ROAD_HALF_WIDTH);
                    let (from, to) = (
                        b.s - BRIDGE_CLEAR_BEFORE as f64,
                        b.s + (b.length + BRIDGE_CLEAR_AFTER) as f64,
                    );
                    assert!(
                        from >= c.start && to < c.end(),
                        "seed {seed}: bridge off its chunk"
                    );
                    for o in &c.obstacles {
                        let (a, e) = o.span();
                        assert!(e < from || a > to, "seed {seed}: {o:?} on bridge {b:?}");
                    }
                }
                for site in &h.sites {
                    ids.push(site.id);
                    if site.kind == HazardKind::Tree {
                        trees += 1;
                        assert_ne!(c.region_at(site.s).region, Region::Desert);
                        let (lo, hi) = site.trunk_span();
                        // A free line is left beside a fallen tree.
                        assert!(
                            lo + ROAD_HALF_WIDTH >= CLEAR_LINE
                                || ROAD_HALF_WIDTH - hi >= CLEAR_LINE
                        );
                    }
                    for o in &c.obstacles {
                        let (a, e) = o.span();
                        assert!(
                            e < site.s - 10.0 || a > site.s + (ROCKFALL_SPREAD + 10.0) as f64,
                            "seed {seed}: {o:?} at site {site:?}"
                        );
                    }
                    for b in &h.bridges {
                        assert!((site.s - b.s).abs() > 30.0, "seed {seed}");
                    }
                }
                for herd in &h.stampedes {
                    ids.push(herd.id);
                    let run = (STAMPEDE_SPEED * (STAMPEDE_RUN_TIME + STAMPEDE_LEAVE_TIME)) as f64;
                    assert!(
                        herd.s - run >= c.start,
                        "seed {seed}: herd runs off its chunk"
                    );
                    for b in &h.bridges {
                        let (lo, hi) = b.deck();
                        assert!(
                            hi < herd.s - run || lo > herd.s,
                            "seed {seed}: herd over a bridge"
                        );
                    }
                }
                for r in &h.rain {
                    let mut k = r.s;
                    while k < r.s + r.length as f64 {
                        assert_ne!(
                            c.region_at(k).region,
                            Region::Desert,
                            "seed {seed}: rain in desert"
                        );
                        k += 25.0;
                    }
                }
            }
            assert!(bridges >= 4, "seed {seed}: {bridges} bridges in 21 km");
            assert!(sites >= 15, "seed {seed}: {sites} sites");
            assert!(rain >= 2, "seed {seed}: {rain} rain");
            assert!(trees > 0 && trees < sites, "seed {seed}: {trees} trees");
            let herds: usize = (0..7)
                .map(|k| Chunk::generate(seed, k).hazards.stampedes.len())
                .sum();
            // About one a kilometre (21 km, though a herd never runs over a
            // chunk's start, a bridge or a cliff).
            assert!((12..=30).contains(&herds), "seed {seed}: {herds} herds");
            let mut unique = ids.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), ids.len(), "site ids repeat");
        }
    }
}
