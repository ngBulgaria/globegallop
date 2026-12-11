//! Billboards (M16 C, user: "they should be everywhere so we add paid ads
//! later there"): boards beside the road about every [`BILLBOARD_SPACING`]
//! metres, alternating sides, placed from the world seed. Board `j` (its
//! slot number) sits near `j` × [`BILLBOARD_SPACING`] along the endless road,
//! the same for everyone and stable for the world: what a board shows is up
//! to the client (the logo now; an ad sold per slot later). They stand
//! beyond the field, so they never touch play, and keep clear of the start
//! line, cliffs, broken bridges and hazard sites (trees and rockfall come
//! from the roadside); a slot that would break those rules has no board.

use crate::rng::Rng;
use crate::world::Chunk;

/// A board about every this many metres (± [`BILLBOARD_JITTER`]; Dec 2026
/// "4x more billboards": was 250 ± 40)…
pub const BILLBOARD_SPACING: f32 = 62.5;
pub const BILLBOARD_JITTER: f32 = 10.0;
/// …this far from the road centre (the field ends at 15 m).
pub const BILLBOARD_OFFSET: f32 = 20.0;
/// Kept this far past the start line.
const START_KEEP: f32 = 100.0;
/// Kept clear of cliff lips (before, after), broken bridges (either end)
/// and hazard sites (either way).
const CLIFF_KEEP: (f32, f32) = (60.0, 40.0);
const BRIDGE_KEEP: f32 = 40.0;
const HAZARD_KEEP: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Billboard {
    /// Stable number of this board (what an ad would be sold for).
    pub slot: u32,
    pub s: f64,
    /// -1 left of the road, +1 right.
    pub side: f32,
}

/// Mixed into the seed so boards don't share the road's random stream.
const BILLBOARD_SALT: u64 = 0xB111_B0A2;

/// The boards on this chunk, sorted by `s`.
pub fn generate_billboards(seed: u64, chunk: &Chunk) -> Vec<Billboard> {
    let spacing = BILLBOARD_SPACING as f64;
    let first = ((chunk.start / spacing).floor() - 1.0).max(0.0) as u64;
    let last = ((chunk.end() / spacing).ceil() + 1.0).max(0.0) as u64;
    let flip = Rng::new(seed ^ BILLBOARD_SALT).chance(0.5);
    let near =
        |s: f64, at: f64, before: f32, after: f32| s > at - before as f64 && s < at + after as f64;
    let mut out = Vec::new();
    for j in first..=last {
        let mut rng = Rng::new(seed ^ BILLBOARD_SALT ^ j.wrapping_mul(0xD6E8_FEB8_6659_FD93));
        let s = (j as f64 + 0.5) * spacing + rng.range(-BILLBOARD_JITTER, BILLBOARD_JITTER) as f64;
        if s < chunk.start || s >= chunk.end() || s < START_KEEP as f64 {
            continue;
        }
        let clear = !chunk
            .cliffs
            .iter()
            .any(|c| near(s, c.s, CLIFF_KEEP.0, CLIFF_KEEP.1))
            && !chunk
                .hazards
                .bridges
                .iter()
                .any(|b| near(s, b.s, BRIDGE_KEEP, b.length + BRIDGE_KEEP))
            && !chunk
                .hazards
                .sites
                .iter()
                .any(|h| near(s, h.s, HAZARD_KEEP, HAZARD_KEEP));
        if clear {
            out.push(Billboard {
                slot: j as u32,
                s,
                side: if (j % 2 == 0) == flip { 1.0 } else { -1.0 },
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn billboards_are_everywhere_spaced_and_clear() {
        for seed in [1, 7, 42] {
            let w = World::generate(seed);
            let mut all = Vec::new();
            for k in 0..7 {
                let c = w.chunk(k);
                for b in &c.billboards {
                    assert!(b.s >= START_KEEP as f64);
                    for cl in &c.cliffs {
                        let d = (b.s - cl.s) as f32;
                        assert!(
                            d <= -CLIFF_KEEP.0 || d >= CLIFF_KEEP.1,
                            "seed {seed}: near a cliff"
                        );
                    }
                    for br in &c.hazards.bridges {
                        let d = (b.s - br.s) as f32;
                        assert!(
                            d <= -BRIDGE_KEEP || d >= br.length + BRIDGE_KEEP,
                            "near a bridge"
                        );
                    }
                    for h in &c.hazards.sites {
                        assert!(
                            ((b.s - h.s) as f32).abs() >= HAZARD_KEEP,
                            "seed {seed}: near a hazard"
                        );
                    }
                }
                all.extend(c.billboards.iter().copied());
            }
            assert_eq!(
                all,
                (0..7)
                    .flat_map(|k| World::generate(seed).chunk(k).billboards.clone())
                    .collect::<Vec<_>>()
            );
            // About one every 62.5 m over 21 km, fewer where something keeps
            // them away (was 60-85 at 250 m).
            assert!(
                all.len() >= 240 && all.len() <= 340,
                "seed {seed}: {} boards",
                all.len()
            );
            for pair in all.windows(2) {
                assert!(pair[1].slot > pair[0].slot, "slots in order");
                assert!(
                    pair[1].s - pair[0].s >= (BILLBOARD_SPACING - 2.0 * BILLBOARD_JITTER) as f64
                );
                if pair[1].slot == pair[0].slot + 1 {
                    assert_eq!(
                        pair[0].side, -pair[1].side,
                        "neighbouring slots alternate sides"
                    );
                }
            }
        }
    }
}
