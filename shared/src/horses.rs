//! The featured race's horses (M30 B): each rides one of six prebuilt
//! strategies, tuned by a few settings within limits. A horse is a small JSON
//! file in the repository's `horses/` folder (read by the server); changes to
//! it come as reviewed pull requests. Every horse rides as well as every
//! other ([`HORSE_SKILL`]): only its strategy and settings set it apart.
//!
//! A strategy becomes a [`Style`], the numbers a bot rides by on top of its
//! skill; [`Style::default`] is the plain bot of the endless road and the
//! races people make, so those don't change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::names::clean_name;
use crate::tuning::FEATURED_HORSES;

/// How well every horse of the stable rides (a bot's skill, 0 weak .. 1
/// strong): good, with the odd lapse.
pub const HORSE_SKILL: f32 = 0.9;

/// The six ways to ride a race.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// Out in front from the start: looks only a little way ahead for a
    /// slipstream and pulls out to pass early.
    FrontRunner,
    /// Sits in the slipstream and doesn't slingshot past anyone until late
    /// in the race, then passes at the first chance.
    Closer,
    /// Rides in somebody's slipstream whenever it can, and waits for a full
    /// tow charge before it slingshots past.
    Shadow,
    /// Kicks riders beside it and jumps onto those ahead.
    Brawler,
    /// Steers for orbs from far off and casts its spells at once.
    Caster,
    /// Takes bends faster than is safe and goes for every pad and ramp.
    RiskTaker,
}

impl Strategy {
    pub const ALL: [Strategy; 6] = [
        Strategy::FrontRunner,
        Strategy::Closer,
        Strategy::Shadow,
        Strategy::Brawler,
        Strategy::Caster,
        Strategy::RiskTaker,
    ];

    /// As in the files.
    pub fn name(self) -> &'static str {
        match self {
            Strategy::FrontRunner => "front_runner",
            Strategy::Closer => "closer",
            Strategy::Shadow => "shadow",
            Strategy::Brawler => "brawler",
            Strategy::Caster => "caster",
            Strategy::RiskTaker => "risk_taker",
        }
    }
}

/// One setting of a strategy: its name in the file, its limits and the value
/// a file that leaves it out gets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub strategy: Strategy,
    pub key: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub about: &'static str,
}

const fn setting(
    strategy: Strategy,
    key: &'static str,
    (min, max): (f32, f32),
    default: f32,
    about: &'static str,
) -> Setting {
    Setting {
        strategy,
        key,
        min,
        max,
        default,
        about,
    }
}

/// Every strategy's settings.
pub const SETTINGS: [Setting; 12] = [
    setting(
        Strategy::FrontRunner,
        "bends",
        (0.85, 1.2),
        1.0,
        "how much of the steering it dares to use in bends (over 1: faster than is safe)",
    ),
    setting(
        Strategy::FrontRunner,
        "slingshot_at",
        (0.3, 1.0),
        0.5,
        "the tow charge at which it pulls out of a slipstream to pass",
    ),
    setting(
        Strategy::Closer,
        "draft",
        (1.0, 3.0),
        2.0,
        "how far ahead it looks for a slipstream, times a plain bot's",
    ),
    setting(
        Strategy::Closer,
        "go_at",
        (0.5, 0.95),
        0.75,
        "how far into the race it starts to slingshot past",
    ),
    setting(
        Strategy::Shadow,
        "draft",
        (1.0, 3.0),
        2.0,
        "how far ahead it looks for a slipstream, times a plain bot's",
    ),
    setting(
        Strategy::Shadow,
        "slingshot_at",
        (0.3, 1.0),
        1.0,
        "the tow charge at which it pulls out of a slipstream to pass",
    ),
    setting(
        Strategy::Brawler,
        "kicks",
        (0.0, 10.0),
        5.0,
        "how often it kicks a rider beside it, times a plain bot",
    ),
    setting(
        Strategy::Brawler,
        "stomps",
        (0.0, 5.0),
        3.0,
        "how often it jumps onto a rider ahead, times a plain bot",
    ),
    setting(
        Strategy::Caster,
        "orbs",
        (1.0, 3.0),
        2.0,
        "how far ahead it looks for orbs, times a plain bot",
    ),
    setting(
        Strategy::Caster,
        "cast",
        (1.0, 4.0),
        2.0,
        "how readily it casts a spell when it helps, times a plain bot",
    ),
    setting(
        Strategy::RiskTaker,
        "bends",
        (0.85, 1.3),
        1.15,
        "how much of the steering it dares to use in bends (over 1: faster than is safe)",
    ),
    setting(
        Strategy::RiskTaker,
        "boosts",
        (1.0, 3.0),
        2.0,
        "how far ahead it looks for speed pads and ramps, times a plain bot",
    ),
];

/// A horse of the stable, as its file says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Horse {
    /// Its place in the stable, 1 to 12; it keeps it for good (the races
    /// remember horses by it).
    pub number: u32,
    /// Made up: no real person, model or company (M30: until its owners
    /// endorse it).
    pub name: String,
    pub strategy: Strategy,
    /// The strategy's settings; one left out has its default.
    #[serde(default)]
    pub settings: BTreeMap<String, f32>,
}

impl Horse {
    /// Is the horse within the rules: a number of the stable, a name by the
    /// name rules, only its strategy's settings, each within its limits?
    pub fn check(&self) -> Result<(), String> {
        if !(1..=FEATURED_HORSES as u32).contains(&self.number) {
            return Err(format!(
                "number {} is not 1 to {FEATURED_HORSES}",
                self.number
            ));
        }
        if clean_name(&self.name).as_deref() != Some(self.name.as_str()) {
            return Err(format!("the name {:?} breaks the name rules", self.name));
        }
        for (key, &value) in &self.settings {
            let Some(s) = self.setting(key) else {
                let known: Vec<&str> = self.settings_known().map(|s| s.key).collect();
                return Err(format!(
                    "{} has no setting {key:?} (it has {})",
                    self.strategy.name(),
                    known.join(", ")
                ));
            };
            if !(s.min..=s.max).contains(&value) {
                return Err(format!("{key} = {value} is not {} to {}", s.min, s.max));
            }
        }
        Ok(())
    }

    fn settings_known(&self) -> impl Iterator<Item = &'static Setting> + '_ {
        SETTINGS.iter().filter(|s| s.strategy == self.strategy)
    }

    /// Every setting of its strategy with its value, those the file leaves
    /// out too.
    pub fn settings_in_full(&self) -> BTreeMap<&'static str, f32> {
        self.settings_known()
            .map(|s| (s.key, self.get(s.key)))
            .collect()
    }

    fn setting(&self, key: &str) -> Option<&'static Setting> {
        self.settings_known().find(|s| s.key == key)
    }

    /// A setting's value: the file's, else its default.
    pub fn get(&self, key: &str) -> f32 {
        let s = self.setting(key).expect("a setting of this strategy");
        let value = self.settings.get(key).copied().unwrap_or(s.default);
        value.clamp(s.min, s.max)
    }

    /// How it rides.
    pub fn style(&self) -> Style {
        let plain = Style::default();
        match self.strategy {
            Strategy::FrontRunner => Style {
                draft: 0.5,
                bends: self.get("bends"),
                sling_at: Some(self.get("slingshot_at")),
                ..plain
            },
            Strategy::Closer => Style {
                go_at: self.get("go_at"),
                draft: self.get("draft"),
                sling_at: Some(0.3),
                ..plain
            },
            Strategy::Shadow => Style {
                draft: self.get("draft"),
                sling_at: Some(self.get("slingshot_at")),
                ..plain
            },
            Strategy::Brawler => Style {
                kicks: self.get("kicks"),
                stomps: self.get("stomps"),
                ..plain
            },
            Strategy::Caster => Style {
                orbs: self.get("orbs"),
                cast: self.get("cast"),
                ..plain
            },
            Strategy::RiskTaker => Style {
                bends: self.get("bends"),
                boosts: self.get("boosts"),
                ..plain
            },
        }
    }
}

/// Is the stable whole: every horse within the rules, numbers 1 to 12 each
/// once, no name twice?
pub fn check_stable(horses: &[Horse]) -> Result<(), String> {
    for h in horses {
        h.check().map_err(|e| format!("{}: {e}", h.name))?;
    }
    for number in 1..=FEATURED_HORSES as u32 {
        match horses.iter().filter(|h| h.number == number).count() {
            0 => return Err(format!("no horse has number {number}")),
            1 => {}
            _ => return Err(format!("number {number} is taken twice")),
        }
    }
    if horses.len() != FEATURED_HORSES {
        return Err(format!("{} horses, not {FEATURED_HORSES}", horses.len()));
    }
    let key = |h: &Horse| crate::names::name_key(&h.name);
    for (k, h) in horses.iter().enumerate() {
        if horses[..k].iter().any(|o| key(o) == key(h)) {
            return Err(format!("the name {:?} is taken twice", h.name));
        }
    }
    Ok(())
}

/// How a bot rides beyond its skill: the numbers a strategy sets. The
/// default is the plain bot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// No slingshot until `go_at` of the race is behind it (in a race; 0:
    /// from the start).
    pub go_at: f32,
    /// How far ahead it looks for a slipstream, times its skill's (0: never
    /// tucks in).
    pub draft: f32,
    /// The tow charge at which it pulls out to slingshot (`None`: its
    /// skill's).
    pub sling_at: Option<f32>,
    /// How often it kicks and jumps onto riders, times a plain bot.
    pub kicks: f32,
    pub stomps: f32,
    /// How far ahead it looks for orbs, and how readily it casts, times a
    /// plain bot.
    pub orbs: f32,
    pub cast: f32,
    /// How far ahead it looks for pads and ramps, times a plain bot.
    pub boosts: f32,
    /// How much of the steering it dares to use in bends, times its skill's.
    pub bends: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            go_at: 0.0,
            draft: 1.0,
            sling_at: None,
            kicks: 1.0,
            stomps: 1.0,
            orbs: 1.0,
            cast: 1.0,
            boosts: 1.0,
            bends: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horse(strategy: Strategy, settings: &[(&str, f32)]) -> Horse {
        Horse {
            number: 1,
            name: "Copper Comet".into(),
            strategy,
            settings: settings.iter().map(|&(k, v)| (k.to_string(), v)).collect(),
        }
    }

    #[test]
    fn every_strategy_has_settings_with_sane_defaults() {
        for strategy in Strategy::ALL {
            let mine: Vec<_> = SETTINGS.iter().filter(|s| s.strategy == strategy).collect();
            assert_eq!(mine.len(), 2, "{strategy:?}");
            for s in mine {
                assert!(
                    s.min < s.max && (s.min..=s.max).contains(&s.default),
                    "{s:?}"
                );
            }
            let h = horse(strategy, &[]);
            assert_eq!(h.check(), Ok(()));
            assert_ne!(
                h.style(),
                Style::default(),
                "{strategy:?} rides like a plain bot"
            );
        }
    }

    #[test]
    fn a_horse_out_of_the_rules_is_refused() {
        let ok = horse(Strategy::Closer, &[("draft", 1.5)]);
        assert_eq!(ok.check(), Ok(()));
        assert_eq!(ok.style().draft, 1.5);
        assert_eq!(ok.style().go_at, 0.75, "the default");
        let bad = [
            horse(Strategy::Closer, &[("draft", 3.5)]),
            horse(Strategy::Closer, &[("kicks", 2.0)]),
            Horse {
                number: 13,
                ..ok.clone()
            },
            Horse {
                name: "  Two  spaces ".into(),
                ..ok.clone()
            },
        ];
        for h in bad {
            assert!(h.check().is_err(), "{h:?}");
        }
    }

    #[test]
    fn a_file_reads_with_the_strategy_by_name() {
        let h: Horse =
            postcard::from_bytes(&postcard::to_allocvec(&horse(Strategy::RiskTaker, &[])).unwrap())
                .unwrap();
        assert_eq!(h.strategy, Strategy::RiskTaker);
        assert_eq!(Strategy::RiskTaker.name(), "risk_taker");
    }

    #[test]
    fn the_stable_needs_twelve_different_horses() {
        let stable: Vec<Horse> = (1..=12)
            .map(|n| Horse {
                number: n,
                name: format!("Horse {n}"),
                ..horse(Strategy::ALL[n as usize % 6], &[])
            })
            .collect();
        assert_eq!(check_stable(&stable), Ok(()));
        assert!(check_stable(&stable[..11]).is_err());
        let mut twice = stable.clone();
        twice[1].number = 1;
        assert!(check_stable(&twice).is_err());
        let mut same_name = stable.clone();
        same_name[1].name = "HORSE 1".into();
        assert!(check_stable(&same_name).is_err());
    }
}
