//! The featured race's odds (M30 D), worked out without the database: the kinds
//! of bets, each runner's strength from its places, the chance of an outcome,
//! the coefficient the house offers for it, and what a bet comes to once the
//! places are in.
//!
//! Chances follow the strengths one place after the other (the Plackett-Luce
//! way): a runner wins with its share of the field's strength, is second with
//! its share of what is left once the winner is out, and so on. The house
//! takes [`BET_MARGIN`]; money the house already owes on an outcome shortens
//! its coefficient ([`BET_LIQUIDITY`], at most [`BET_SHORTEN_MAX`]), never
//! lengthens one, so bets of others can only make yours pay less, never more.

use gallop_shared::tuning::{
    BET_COEF_MAX, BET_COEF_MIN, BET_FORM_RACES, BET_LIQUIDITY, BET_MARGIN, BET_PRIOR_RACES,
    BET_SHORTEN_MAX, FEATURED_HORSES,
};

/// The four kinds of bets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The runner comes 1st.
    Win,
    /// The runner comes 1st, 2nd or 3rd.
    Top3,
    /// The three runners come 1st, 2nd and 3rd, in that order.
    Exact,
    /// The first runner ahead of the second, whatever their places.
    H2h,
}

impl Kind {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "win" => Kind::Win,
            "top3" => Kind::Top3,
            "exact" => Kind::Exact,
            "h2h" => Kind::H2h,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Win => "win",
            Kind::Top3 => "top3",
            Kind::Exact => "exact",
            Kind::H2h => "h2h",
        }
    }

    /// How many runners a bet of this kind names.
    pub fn picks(self) -> usize {
        match self {
            Kind::Win | Kind::Top3 => 1,
            Kind::Exact => 3,
            Kind::H2h => 2,
        }
    }
}

/// A runner's strength from its places in the featured races (latest first;
/// the last [`BET_FORM_RACES`] count): a win counts 3, a 2nd or 3rd 1, over
/// its races and [`BET_PRIOR_RACES`] average ones. A runner with no races, or
/// average ones, has 5/12.
pub fn strength(places: &[usize]) -> f64 {
    let places = &places[..places.len().min(BET_FORM_RACES)];
    let wins = places.iter().filter(|&&p| p == 1).count() as f64;
    let top3 = places.iter().filter(|&&p| p <= 3).count() as f64;
    let prior = BET_PRIOR_RACES as f64;
    let average = 5.0 / FEATURED_HORSES as f64;
    (2.0 * wins + top3 + prior * average) / (places.len() as f64 + prior)
}

/// The chance of a bet of `kind` on `picks` (indices into `strengths`, the
/// field's), from 0 to 1.
pub fn chance(kind: Kind, strengths: &[f64], picks: &[usize]) -> f64 {
    let s = |i: usize| strengths[i];
    let total: f64 = strengths.iter().sum();
    // These three, 1st, 2nd and 3rd.
    let three = |a: usize, b: usize, c: usize| {
        s(a) / total * s(b) / (total - s(a)) * s(c) / (total - s(a) - s(b))
    };
    let others = |i: usize| (0..strengths.len()).filter(move |&j| j != i);
    match (kind, picks) {
        (Kind::Win, &[i]) => s(i) / total,
        (Kind::Top3, &[i]) => {
            let first = s(i) / total;
            let second: f64 = others(i)
                .map(|j| s(j) / total * s(i) / (total - s(j)))
                .sum();
            let third: f64 = others(i)
                .flat_map(|j| {
                    others(i)
                        .filter(move |&k| k != j)
                        .map(move |k| three(j, k, i))
                })
                .sum();
            first + second + third
        }
        (Kind::Exact, &[a, b, c]) => three(a, b, c),
        (Kind::H2h, &[a, b]) => s(a) / (s(a) + s(b)),
        _ => 0.0,
    }
}

/// The coefficient (hundredths) for an outcome of this `chance` on which the
/// house already owes `owed` coins: the chance counts more with every
/// [`BET_LIQUIDITY`] owed, up to [`BET_SHORTEN_MAX`] times; the house keeps
/// [`BET_MARGIN`]; rounded down, within [`BET_COEF_MIN`] and [`BET_COEF_MAX`].
pub fn coefficient(chance: f64, owed: i64) -> u32 {
    let min = (BET_COEF_MIN as f64 * 100.0).round();
    let max = (BET_COEF_MAX as f64 * 100.0).round();
    if chance <= 0.0 {
        return max as u32;
    }
    let pushed = chance * (1.0 + owed.max(0) as f64 / BET_LIQUIDITY as f64);
    let chance = pushed.min(chance * BET_SHORTEN_MAX as f64).min(0.99);
    let fair = (1.0 - BET_MARGIN as f64) / chance;
    // A hair up, so 11.04 isn't 11.03 for want of the last bit.
    ((fair * 100.0 + 1e-6).floor()).clamp(min, max) as u32
}

/// What a bet came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Won,
    Lost,
    /// A runner it names didn't ride: the stake comes back.
    Refund,
}

/// What a bet of `kind` comes to, given where each of its picks came in
/// (`None`: didn't ride), in the bet's order.
pub fn outcome(kind: Kind, places: &[Option<usize>]) -> Outcome {
    let Some(places) = places.iter().copied().collect::<Option<Vec<usize>>>() else {
        return Outcome::Refund;
    };
    let won = match (kind, places.as_slice()) {
        (Kind::Win, &[p]) => p == 1,
        (Kind::Top3, &[p]) => p <= 3,
        (Kind::Exact, &[a, b, c]) => (a, b, c) == (1, 2, 3),
        (Kind::H2h, &[a, b]) => a < b,
        _ => return Outcome::Refund,
    };
    if won { Outcome::Won } else { Outcome::Lost }
}

/// What a won bet pays: the stake times the coefficient, rounded down.
pub fn payout(stake: i64, coef_x100: u32) -> i64 {
    stake * coef_x100 as i64 / 100
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVEN: [f64; FEATURED_HORSES] = [5.0 / 12.0; FEATURED_HORSES];

    #[test]
    fn an_even_field_pays_the_same_on_each_less_the_margin() {
        let win = chance(Kind::Win, &EVEN, &[3]);
        assert!((win - 1.0 / 12.0).abs() < 1e-12);
        assert_eq!(coefficient(win, 0), 1104, "12 × 0.92");
        let top3 = chance(Kind::Top3, &EVEN, &[0]);
        assert!((top3 - 0.25).abs() < 1e-12);
        assert_eq!(coefficient(top3, 0), 368);
        let exact = chance(Kind::Exact, &EVEN, &[0, 1, 2]);
        assert!((exact - 1.0 / 1320.0).abs() < 1e-12);
        assert_eq!(coefficient(exact, 0), 100_000, "1214.4 capped at 1000");
        assert_eq!(coefficient(chance(Kind::H2h, &EVEN, &[4, 7]), 0), 184);
    }

    #[test]
    fn chances_of_all_outcomes_add_up() {
        let strengths: Vec<f64> = (1..=12).map(|k| k as f64 / 10.0).collect();
        let n = strengths.len();
        let all = |kind| (0..n).map(|i| chance(kind, &strengths, &[i])).sum::<f64>();
        assert!((all(Kind::Win) - 1.0).abs() < 1e-9);
        assert!((all(Kind::Top3) - 3.0).abs() < 1e-9);
        let mut exact = 0.0;
        for a in 0..n {
            for b in (0..n).filter(|&b| b != a) {
                for c in (0..n).filter(|&c| c != a && c != b) {
                    exact += chance(Kind::Exact, &strengths, &[a, b, c]);
                }
            }
        }
        assert!((exact - 1.0).abs() < 1e-9);
        let h2h = chance(Kind::H2h, &strengths, &[2, 9]) + chance(Kind::H2h, &strengths, &[9, 2]);
        assert!((h2h - 1.0).abs() < 1e-12);
        // The stronger is likelier in every kind.
        assert!(chance(Kind::Win, &strengths, &[11]) > chance(Kind::Win, &strengths, &[0]));
        assert!(chance(Kind::Top3, &strengths, &[11]) > chance(Kind::Top3, &strengths, &[10]));
        assert!(chance(Kind::H2h, &strengths, &[11, 0]) > 0.5);
    }

    #[test]
    fn strength_comes_from_the_record_and_a_new_runner_starts_even() {
        let even = 5.0 / 12.0;
        assert!((strength(&[]) - even).abs() < 1e-12);
        assert!(strength(&[1, 1, 2, 1]) > strength(&[4, 5, 3]));
        assert!(strength(&[12; 50]) < strength(&[12]), "more races, surer");
        // Average places are average.
        assert!((strength(&[1, 4, 5, 6, 7, 8, 9, 10, 11, 12, 2, 3]) - even).abs() < 1e-12);
        // Only the last BET_FORM_RACES count.
        let mut long = vec![12; BET_FORM_RACES];
        long.extend([1; 50]);
        assert_eq!(strength(&long), strength(&vec![12; BET_FORM_RACES]));
    }

    #[test]
    fn money_shortens_a_coefficient_within_limits_and_never_lengthens_one() {
        let win = 1.0 / 12.0;
        let plain = coefficient(win, 0);
        assert_eq!(coefficient(win, -500), plain);
        assert_eq!(coefficient(win, 5000), 552, "owing the liquidity: half");
        assert!(coefficient(win, 1000) < plain);
        assert_eq!(coefficient(win, 1_000_000), 368, "a third at most");
        assert_eq!(coefficient(0.9, 0), 102);
        assert_eq!(coefficient(0.9, 1_000_000), 101, "never below 1.01");
        assert_eq!(coefficient(0.0, 0), 100_000);
    }

    #[test]
    fn each_kind_is_settled_by_the_places() {
        use Outcome::*;
        assert_eq!(outcome(Kind::Win, &[Some(1)]), Won);
        assert_eq!(outcome(Kind::Win, &[Some(2)]), Lost);
        assert_eq!(outcome(Kind::Win, &[None]), Refund);
        assert_eq!(outcome(Kind::Top3, &[Some(3)]), Won);
        assert_eq!(outcome(Kind::Top3, &[Some(4)]), Lost);
        assert_eq!(outcome(Kind::Exact, &[Some(1), Some(2), Some(3)]), Won);
        assert_eq!(outcome(Kind::Exact, &[Some(2), Some(1), Some(3)]), Lost);
        assert_eq!(outcome(Kind::Exact, &[Some(1), None, Some(3)]), Refund);
        assert_eq!(outcome(Kind::H2h, &[Some(9), Some(11)]), Won);
        assert_eq!(outcome(Kind::H2h, &[Some(2), Some(1)]), Lost);
        assert_eq!(outcome(Kind::H2h, &[Some(2), None]), Refund);
        assert_eq!(
            outcome(Kind::Win, &[Some(1), Some(2)]),
            Refund,
            "wrong shape"
        );
        assert_eq!(payout(30, 1104), 331);
        assert_eq!(payout(1, 101), 1);
    }
}
