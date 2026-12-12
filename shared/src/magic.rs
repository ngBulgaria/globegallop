//! Magic: the five spells, the orbs that hand them out (placed from the
//! world seed), things spells leave on the road, and which spell a rider
//! gets. The rules that use them live in [`crate::rider`] (casting and
//! effects on yourself) and [`crate::sim`] (pickups, shields, vines).

use serde::{Deserialize, Serialize};

use crate::rng::Rng;
use crate::tuning::*;
use crate::world::signed_delta;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spell {
    /// Blocks one kick, landing or vine; runs out after [`SHIELD_TIME`].
    Shield,
    /// The next kick reaches twice as far and breaks shields.
    Thunder,
    /// Full stamina and a short speed burst.
    Wind,
    /// Drops a vine behind you; the first rider over it stumbles.
    Vine,
    /// Fires a rocket at the nearest rider ahead (see [`rocket_target`]);
    /// a hit knocks them off. With nobody ahead in range it hits nothing.
    Rocket,
}

impl Spell {
    pub const ALL: [Spell; 5] = [
        Spell::Shield,
        Spell::Thunder,
        Spell::Wind,
        Spell::Vine,
        Spell::Rocket,
    ];

    /// Lowercase name, as the client shows it.
    pub fn name(self) -> &'static str {
        match self {
            Spell::Shield => "shield",
            Spell::Thunder => "thunder",
            Spell::Wind => "wind",
            Spell::Vine => "vine",
            Spell::Rocket => "rocket",
        }
    }
}

/// An orb floating over the road, at road position `s`, sideways `x`. Its
/// `id` (row × lanes + lane) is the same for everyone, so the server can say
/// which orbs are taken.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Orb {
    pub id: u32,
    pub s: f64,
    pub x: f32,
}

/// Mixed into the seed so orb rows don't share the road's random stream.
const ORB_SALT: u64 = 0x00DB_50F4_A61C;

/// Where orb row `row` is: about [`ORB_ROW_SPACING`] apart, jittered by its
/// own random number, so any stretch of the endless road knows its rows
/// without the ones before.
fn orb_row(seed: u64, row: u64) -> f64 {
    let mut rng = Rng::new(seed ^ ORB_SALT ^ row.wrapping_mul(0xA24B_AED4_963E_E407));
    let jitter = ORB_ROW_JITTER.min(ORB_ROW_SPACING * 0.25);
    (row as f64 + 0.5) * ORB_ROW_SPACING as f64 + rng.range(-jitter, jitter) as f64
}

/// The rows of orbs ([`ORB_LANES`]) across the road from `from` to `to` (road
/// positions), sorted by `s`.
pub fn generate_orbs(seed: u64, from: f64, to: f64) -> Vec<Orb> {
    let spacing = ORB_ROW_SPACING as f64;
    let first = ((from / spacing).floor() - 1.0).max(0.0) as u64;
    let last = ((to / spacing).ceil() + 1.0).max(0.0) as u64;
    let mut orbs = Vec::new();
    for row in first..=last {
        let s = orb_row(seed, row);
        if s < from || s >= to {
            continue;
        }
        for (lane, x) in ORB_LANES.into_iter().enumerate() {
            orbs.push(Orb {
                id: row as u32 * ORB_LANES.len() as u32 + lane as u32,
                s,
                x,
            });
        }
    }
    orbs
}

/// What a thing on the road is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityKind {
    Vine,
    /// A tree falling or fallen across the road (M15 C). `x` is its root;
    /// `ttl` runs through falling, lying on the road and being cleared
    /// away (see `sim::hazard_phase`); `owner` is its site's index.
    Tree,
    /// A boulder of a rockfall, falling or on the road; `owner` is its
    /// site's index.
    Boulder,
    /// A Fire Rocket in flight; `owner` fired it.
    Rocket,
    /// A herd of cattle charging down the road (M23): `s` is its front
    /// (it runs toward lower `s`), `x` the middle of the road it covers
    /// (see `hazards::stampede_band`); `ttl` runs through running, leaving
    /// the road and the spot re-arming (see `sim::stampede_phase`); `owner`
    /// is the herd's id.
    Stampede,
}

/// A spell's object or a hazard on the road (sent to clients within view).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub id: u32,
    pub kind: EntityKind,
    pub s: f64,
    pub x: f32,
    /// Seconds left before it disappears.
    pub ttl: f32,
    /// Rider who cast it (immune to it, and named when it trips someone).
    pub owner: u32,
}

/// How a rider's situation weighs the spell they get from an orb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Normal,
    /// Top streak among the riders around (weaker, defensive spells).
    Leader,
    /// Far behind the nearest rider ahead (mostly Wind Gallop).
    FarBehind,
}

impl Standing {
    pub fn weights(self) -> [u32; 5] {
        match self {
            Standing::Normal => SPELL_WEIGHTS,
            Standing::Leader => SPELL_WEIGHTS_LEADER,
            Standing::FarBehind => SPELL_WEIGHTS_BEHIND,
        }
    }
}

/// The rider a Fire Rocket cast from road position `s` goes at: the
/// nearest of `targets` (id, road position) ahead within [`ROCKET_RANGE`],
/// with how far ahead they are. Shared by the sim, bots and prediction.
pub fn rocket_target(s: f64, targets: impl IntoIterator<Item = (u32, f64)>) -> Option<(u32, f32)> {
    targets
        .into_iter()
        .map(|(id, ts)| (id, signed_delta(s, ts)))
        .filter(|&(_, ds)| ds > 0.0 && ds <= ROCKET_RANGE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The chance a Fire Rocket hits a rider `distance` metres ahead: certain
/// point blank, [`ROCKET_MIN_CHANCE`] at [`ROCKET_RANGE`].
pub fn rocket_chance(distance: f32) -> f32 {
    1.0 - (1.0 - ROCKET_MIN_CHANCE) * (distance / ROCKET_RANGE).clamp(0.0, 1.0)
}

/// Picks a spell at random, weighted by `standing`.
pub fn pick_spell(rng: &mut Rng, standing: Standing) -> Spell {
    let weights = standing.weights();
    let total: u32 = weights.iter().sum();
    let mut roll = rng.range_usize(0, total as usize - 1) as u32;
    for (spell, w) in Spell::ALL.into_iter().zip(weights) {
        if roll < w {
            return spell;
        }
        roll -= w;
    }
    Spell::Shield
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orb_rows_are_deterministic_spaced_and_numbered_along_the_road() {
        assert_eq!(
            generate_orbs(7, 0.0, 20_000.0),
            generate_orbs(7, 0.0, 20_000.0)
        );
        assert_ne!(
            generate_orbs(7, 0.0, 20_000.0),
            generate_orbs(8, 0.0, 20_000.0)
        );
        for seed in 0..50 {
            let orbs = generate_orbs(seed, 0.0, 20_000.0);
            assert_eq!(orbs.len() % 4, 0);
            let rows: Vec<f64> = orbs.iter().step_by(4).map(|o| o.s).collect();
            assert!(
                (74..=76).contains(&rows.len()),
                "seed {seed}: {} rows",
                rows.len()
            );
            for pair in rows.windows(2) {
                let gap = pair[1] - pair[0];
                assert!((160.0..=375.0).contains(&gap), "seed {seed}: gap {gap}");
            }
            assert!(
                orbs.windows(2)
                    .all(|w| w[0].s <= w[1].s && w[0].id < w[1].id)
            );
        }
        // Any stretch, however far, gives the same orbs as a longer one around it.
        let far = 5_000_000.0;
        let whole = generate_orbs(3, far, far + 6000.0);
        let mut parts = generate_orbs(3, far, far + 2500.0);
        parts.extend(generate_orbs(3, far + 2500.0, far + 6000.0));
        assert_eq!(whole, parts);
    }

    #[test]
    fn spell_choice_follows_the_weights() {
        let count = |standing| {
            let mut rng = Rng::new(3);
            let mut n = [0u32; 5];
            for _ in 0..10_000 {
                n[pick_spell(&mut rng, standing) as usize] += 1;
            }
            n
        };
        let normal = count(Standing::Normal);
        let leader = count(Standing::Leader);
        let behind = count(Standing::FarBehind);
        assert!(normal.iter().all(|&n| n > 1400), "{normal:?}");
        // Riders far behind mostly get Wind Gallop; leaders get fewer Thunder Kicks.
        assert!(behind[2] > 5500, "{behind:?}");
        assert!(leader[1] < normal[1] / 2, "{leader:?} vs {normal:?}");
        // Same seed, same picks.
        assert_eq!(count(Standing::Normal), normal);
    }

    #[test]
    fn a_rocket_goes_at_the_nearest_rider_ahead_in_range() {
        let targets = [(1, 130.0), (2, 112.0), (3, 95.0), (4, 145.0)];
        assert_eq!(rocket_target(100.0, targets), Some((2, 12.0)));
        // Nobody ahead within range.
        assert_eq!(rocket_target(100.0, [(3, 95.0), (4, 141.0)]), None);
        assert_eq!(rocket_chance(0.0), 1.0);
        assert!((rocket_chance(20.0) - 0.9).abs() < 1e-6);
        assert!((rocket_chance(ROCKET_RANGE) - ROCKET_MIN_CHANCE).abs() < 1e-6);
    }
}
