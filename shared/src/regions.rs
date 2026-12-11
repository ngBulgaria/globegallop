//! Themed regions along the road (steppe, desert, snow, forest, tech city,
//! old city, villages), from the seed. They only change how the world looks and sounds (and which hazards
//! grow where); the rules are the same everywhere. Client and server derive
//! the same layout, so nothing about regions is sent.
//!
//! On the endless road (M16 D) region `j` starts about `j` × 2.25 km from the
//! start line, jittered by its own random number, so any position knows its
//! region without the ones before: lengths stay 1.5-3 km. Neighbours always
//! differ: even-numbered regions pick any kind, each odd one a kind unlike
//! both its (even) neighbours. The first, holding the start line, is steppe.

use crate::rng::Rng;

/// Each region is this long (metres).
pub const REGION_LENGTH_MIN: f32 = 1500.0;
pub const REGION_LENGTH_MAX: f32 = 3000.0;
/// Mixed into the seed so regions don't share the road's random stream.
const REGION_SALT: u64 = 0x5EA5_0115_A1D5;
/// Regions start every this many metres on average (± `REGION_JITTER`).
const REGION_STEP: f64 = ((REGION_LENGTH_MIN + REGION_LENGTH_MAX) / 2.0) as f64;
const REGION_JITTER: f64 = ((REGION_LENGTH_MAX - REGION_LENGTH_MIN) / 4.0) as f64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Steppe,
    Desert,
    Snow,
    Forest,
    /// Glass towers, neon and street lamps (Dec 2026).
    TechCity,
    /// Stone townhouses, bell towers and old walls (Dec 2026).
    OldCity,
    /// Cottages, barns, fences, haystacks and windmills (Dec 2026).
    Village,
}

impl Region {
    pub const ALL: [Region; 7] = [
        Region::Steppe,
        Region::Desert,
        Region::Snow,
        Region::Forest,
        Region::TechCity,
        Region::OldCity,
        Region::Village,
    ];

    /// Made-up place names for this kind of region (for "Entering ...").
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Region::Steppe => &[
                "the Golden Steppe",
                "the Windy Plains",
                "the Grass Sea",
                "the Nomad Flats",
            ],
            Region::Desert => &[
                "the Copper Dunes",
                "the Sunscorch Waste",
                "the Red Sands",
                "the Mirage Basin",
            ],
            Region::Snow => &[
                "the Frost Pass",
                "the Whitepeak Trail",
                "the Icewind Reach",
                "the Silver Tundra",
            ],
            Region::Forest => &[
                "Deepwood",
                "Mossy Hollow",
                "the Old Pine Forest",
                "Fernwood",
            ],
            Region::TechCity => &["Neon Heights", "Glassport", "Voltara", "Chromeville"],
            Region::OldCity => &[
                "Old Kesterburg",
                "the Walled Quarter",
                "Lanternmarket",
                "the Old Bastion",
            ],
            Region::Village => &["Little Hayfield", "Applewick", "Thornby Green", "Millbrook"],
        }
    }

    pub fn index(self) -> u8 {
        self as u8
    }
}

/// One stretch of road: from `start` for `length` metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionSpan {
    /// Its number along the road (0 holds the start line).
    pub index: u64,
    pub start: f64,
    pub length: f32,
    pub region: Region,
    /// Index into `region.names()`.
    pub name: u8,
}

impl RegionSpan {
    pub fn name(&self) -> &'static str {
        self.region.names()[self.name as usize]
    }
}

/// A random stream for region `j` (and a purpose, `what`).
fn rng_for(seed: u64, j: u64, what: u64) -> Rng {
    Rng::new(seed ^ REGION_SALT ^ j.wrapping_mul(0x9FB2_1C65_1E98_DF25) ^ what)
}

/// Where region `j` starts.
fn boundary(seed: u64, j: u64) -> f64 {
    if j == 0 {
        return f64::NEG_INFINITY; // the first runs back past the start line
    }
    let jitter = rng_for(seed, j, 1).range(-1.0, 1.0) as f64 * REGION_JITTER;
    j as f64 * REGION_STEP + jitter
}

/// The kind an even-numbered region would pick (region 0 is steppe).
fn free_kind(seed: u64, j: u64) -> Region {
    if j == 0 {
        return Region::Steppe;
    }
    Region::ALL[rng_for(seed, j, 2).range_usize(0, Region::ALL.len() - 1)]
}

/// The kind of region `j`: even ones pick freely, odd ones avoid both
/// neighbours, so neighbours always differ.
fn kind(seed: u64, j: u64) -> Region {
    if j.is_multiple_of(2) {
        return free_kind(seed, j);
    }
    let (before, after) = (free_kind(seed, j - 1), free_kind(seed, j + 1));
    let allowed: Vec<Region> = Region::ALL
        .into_iter()
        .filter(|&k| k != before && k != after)
        .collect();
    allowed[rng_for(seed, j, 3).range_usize(0, allowed.len() - 1)]
}

/// Region `j` in full.
pub fn region(seed: u64, j: u64) -> RegionSpan {
    let start = boundary(seed, j).max(-1.0e9);
    let region = kind(seed, j);
    let name = rng_for(seed, j, 4).range_usize(0, region.names().len() - 1) as u8;
    let start = if j == 0 { 0.0 } else { start };
    RegionSpan {
        index: j,
        start,
        length: (boundary(seed, j + 1) - start) as f32,
        region,
        name,
    }
}

/// The region holding road position `s` (anything before the start line
/// belongs to the first).
pub fn region_at(seed: u64, s: f64) -> RegionSpan {
    let guess = (s / REGION_STEP).floor().max(0.0) as u64;
    let mut j = guess.saturating_sub(1);
    while boundary(seed, j + 1) <= s {
        j += 1;
    }
    region(seed, j)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_regions() {
        let list = |seed| (0..20).map(|j| region(seed, j)).collect::<Vec<_>>();
        assert_eq!(list(7), list(7));
        assert_ne!(list(7), list(8));
    }

    #[test]
    fn regions_follow_on_with_lengths_in_bounds() {
        for seed in 0..200 {
            for j in 1..60 {
                let r = region(seed, j);
                let next = region(seed, j + 1);
                assert!((r.start + r.length as f64 - next.start).abs() < 0.01);
                assert!(
                    r.length >= REGION_LENGTH_MIN - 0.05 && r.length <= REGION_LENGTH_MAX + 0.05,
                    "seed {seed} region {j}: {}",
                    r.length
                );
            }
        }
    }

    #[test]
    fn neighbours_differ_and_the_start_is_steppe() {
        for seed in 0..200 {
            for j in 0..200 {
                assert_ne!(kind(seed, j), kind(seed, j + 1), "seed {seed} region {j}");
            }
            for s in [-300.0, 0.0, 300.0, 1000.0] {
                assert_eq!(
                    region_at(seed, s).region,
                    Region::Steppe,
                    "seed {seed} at {s}"
                );
            }
        }
    }

    #[test]
    fn every_kind_shows_up_within_270_km() {
        for seed in 0..200 {
            let kinds: Vec<Region> = (0..120).map(|j| region(seed, j).region).collect();
            for k in Region::ALL {
                assert!(kinds.contains(&k), "seed {seed}: no {k:?} in 270 km");
            }
        }
    }

    #[test]
    fn lookup_finds_the_region_holding_a_position_however_far() {
        for seed in [5, 6] {
            for j in [1, 2, 3, 10, 4_000, 4_000_000] {
                let r = region(seed, j);
                for f in [0.01, 0.5, 0.99] {
                    let s = r.start + r.length as f64 * f;
                    assert_eq!(region_at(seed, s).index, j, "region {j} at {f}");
                }
            }
        }
    }
}
