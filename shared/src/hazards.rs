//! Hazards (M15 C), placed from the world seed: trees and rockfall sites
//! beside the road that go off as riders come near (see `sim.rs` for what
//! happens then), rain stretches where bends push harder, and broken
//! bridges with a hole to jump or a narrow beam to ride (see `rider.rs`).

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
                HazardKind::Tree => rng.range(TREE_SPACING_MIN, TREE_SPACING_MAX),
                HazardKind::Rockfall => rng.range(ROCKFALL_SPACING_MIN, ROCKFALL_SPACING_MAX),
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

    Hazards {
        sites,
        bridges,
        rain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let mut unique = ids.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), ids.len(), "site ids repeat");
        }
    }
}
