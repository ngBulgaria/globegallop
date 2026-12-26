//! How a featured race went, rider by rider (M36): what the results don't
//! say and a model can learn from later (M31), and the moments worth seeing
//! again. Built from the race's events as it runs, kept for good as JSON.
//!
//! Riders go by the `id` they had in the race and their place; a person is
//! only "a person": whose place it was is in `featured_results`, as long as
//! that account and its records are there.

use std::collections::BTreeMap;

use gallop_shared::coded::Crash;
use gallop_shared::golden::RIDING;
use gallop_shared::hazards::HazardKind;
use gallop_shared::horses::{Horse, Strategy};
use gallop_shared::magic::Spell;
use gallop_shared::race::{Race, RaceRules, RaceView};
use gallop_shared::sim::{Event, UnseatHow};
use gallop_shared::tuning::RACE_LINE;
use serde::Serialize;

/// A new leader counts once they have led for this long, seconds: two riders
/// side by side swap places all the time.
const LEAD_HELD_S: f32 = 3.0;

type Counts = BTreeMap<&'static str, u32>;

/// A horse as it was that day.
#[derive(Debug, Clone, Serialize)]
struct HorseThen {
    number: u32,
    name: String,
    strategy: Strategy,
    settings: BTreeMap<&'static str, f32>,
}

/// One rider's race.
#[derive(Debug, Clone, Default, Serialize)]
struct Runner {
    id: u32,
    place: usize,
    /// Where they started, 1 on pole.
    grid: usize,
    /// `None`: a person rode.
    horse: Option<HorseThen>,
    /// It rode by code of its own (M31)…
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    by_code: bool,
    /// …until that crashed, and its strategy rode on.
    #[serde(skip_serializing_if = "Option::is_none")]
    code_crashed: Option<CodeCrash>,
    /// `None`: not finished.
    finish_s: Option<f64>,
    /// Left the race.
    left: bool,
    laps_s: Vec<f64>,
    /// Their place as they passed each full km (but the last), and how long
    /// after the first rider there.
    place_at_km: Vec<usize>,
    behind_at_km_s: Vec<f64>,
    knocked_off: u32,
    falls: Counts,
    stumbles: Counts,
    spells_picked: Counts,
    spells_cast: Counts,
    speed_pads: u32,
    /// Flights off cliffs and ramps, landed well.
    good_landings: u32,
    slingshots: u32,
}

#[derive(Debug, Clone, Serialize)]
struct CodeCrash {
    t: f64,
    why: String,
}

#[derive(Debug, Clone, Serialize)]
struct KnockOff {
    t: f64,
    by: u32,
    victim: u32,
    how: &'static str,
    km: f64,
}

/// A moment worth seeing again, `t` seconds after GO.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Highlight {
    t: f64,
    kind: &'static str,
    riders: Vec<u32>,
}

/// The JSON kept.
#[derive(Serialize)]
struct Kept<'a> {
    laps: u32,
    lap_km: f64,
    seed: u32,
    /// How the game rode then (see [`RIDING`]).
    riding: String,
    runners: Vec<&'a Runner>,
    knock_offs: &'a [KnockOff],
    highlights: Vec<Highlight>,
}

#[derive(Debug, Clone)]
pub(crate) struct Summary {
    rules: RaceRules,
    seed: u32,
    runners: BTreeMap<u32, Runner>,
    knock_offs: Vec<KnockOff>,
    highlights: Vec<Highlight>,
    /// How many riders passed each km, and when the first did.
    passed: Vec<(usize, f32)>,
    /// Who leads and since when, and the last leader that counted.
    leads: Option<(u32, f32)>,
    led: Option<u32>,
}

/// Seconds (or km) to the hundredth: a tick is 0.05 s.
fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn spell_name(spell: Spell) -> &'static str {
    match spell {
        Spell::Shield => "shield",
        Spell::Thunder => "thunder",
        Spell::Wind => "wind",
        Spell::Vine => "vine",
        Spell::Lasso => "lasso",
    }
}

fn hazard_name(hazard: HazardKind) -> &'static str {
    match hazard {
        HazardKind::Tree => "tree",
        HazardKind::Rockfall => "boulder",
        HazardKind::Stampede => "cattle",
    }
}

impl Summary {
    /// Of a race about to start: its riders in grid order, each with the
    /// horse it is (`None`: a person).
    pub(crate) fn new<'a>(
        rules: RaceRules,
        seed: u32,
        riders: impl Iterator<Item = (u32, Option<&'a Horse>)>,
    ) -> Self {
        let runners = riders.enumerate().map(|(k, (id, horse))| {
            let runner = Runner {
                id,
                grid: k + 1,
                horse: horse.map(|h| HorseThen {
                    number: h.number,
                    name: h.name.clone(),
                    strategy: h.strategy,
                    settings: h.settings_in_full(),
                }),
                ..Runner::default()
            };
            (id, runner)
        });
        Self {
            rules,
            seed,
            runners: runners.collect(),
            knock_offs: Vec::new(),
            highlights: vec![Highlight {
                t: 0.0,
                kind: "start",
                riders: Vec::new(),
            }],
            passed: Vec::new(),
            leads: None,
            led: None,
        }
    }

    /// This horse rides by code of its own.
    pub(crate) fn rides_by_code(&mut self, id: u32) {
        if let Some(r) = self.runners.get_mut(&id) {
            r.by_code = true;
        }
    }

    /// Its code crashed, `time` seconds after GO.
    pub(crate) fn code_crashed(&mut self, crash: &Crash, time: f32) {
        if let Some(r) = self.runners.get_mut(&crash.id) {
            r.code_crashed = Some(CodeCrash {
                t: round(time as f64),
                why: crash.why.chars().take(200).collect(),
            });
        }
    }

    /// A tick of the race: how everyone stands after it, and what happened to
    /// those still racing.
    pub(crate) fn step(&mut self, view: &RaceView, events: &[Event]) {
        if view.countdown > 0.0 {
            return;
        }
        for event in events {
            self.event(event, view);
        }
        self.pass_km(view);
        self.lead(view);
    }

    fn event(&mut self, event: &Event, view: &RaceView) {
        let mut on = |id: u32, count: &dyn Fn(&mut Runner)| {
            if let Some(r) = self.runners.get_mut(&id) {
                count(r);
            }
        };
        let add = |counts: &mut Counts, what| *counts.entry(what).or_default() += 1;
        match *event {
            Event::Unseat {
                by, victim, how, ..
            } => {
                let how = match how {
                    UnseatHow::Kick => "kick",
                    UnseatHow::Landing => "landing",
                    UnseatHow::Lasso => "lasso",
                };
                on(by, &|r| r.knocked_off += 1);
                on(victim, &|r| add(&mut r.falls, how));
                let place = view.lines.iter().position(|l| l.id == victim);
                let km = place.map_or(0.0, |k| (view.lines[k].s - RACE_LINE) / 1000.0);
                let t = round(view.time as f64);
                self.knock_offs.push(KnockOff {
                    t,
                    by,
                    victim,
                    how,
                    km: round(km),
                });
                if place.is_some_and(|k| k < 3) {
                    self.highlights.push(Highlight {
                        t,
                        kind: "knock_off",
                        riders: vec![by, victim],
                    });
                }
            }
            Event::FellOffRoad { rider } => on(rider, &|r| add(&mut r.falls, "road")),
            Event::FellInGap { rider } => on(rider, &|r| add(&mut r.falls, "bridge")),
            Event::HitRock { rider, thrown } => on(rider, &|r| {
                add(
                    if thrown {
                        &mut r.falls
                    } else {
                        &mut r.stumbles
                    },
                    "rock",
                )
            }),
            Event::HazardHit {
                rider,
                hazard,
                thrown,
            } => on(rider, &|r| {
                let counts = if thrown {
                    &mut r.falls
                } else {
                    &mut r.stumbles
                };
                add(counts, hazard_name(hazard))
            }),
            Event::Slipped { rider } => on(rider, &|r| add(&mut r.stumbles, "mud")),
            Event::Stumbled { rider, .. } => on(rider, &|r| add(&mut r.stumbles, "vine")),
            Event::CliffLanding { rider, good: true } => on(rider, &|r| r.good_landings += 1),
            Event::CliffLanding { rider, good: false } => {
                on(rider, &|r| add(&mut r.stumbles, "landing"))
            }
            Event::SpellPicked { rider, spell } => {
                on(rider, &|r| add(&mut r.spells_picked, spell_name(spell)))
            }
            Event::SpellCast { rider, spell } => {
                on(rider, &|r| add(&mut r.spells_cast, spell_name(spell)))
            }
            Event::SpeedPad { rider } => on(rider, &|r| r.speed_pads += 1),
            Event::Slingshot { rider } => on(rider, &|r| r.slingshots += 1),
            _ => {}
        }
    }

    /// Notes who passed a full km; the last one is the finish, which the
    /// results have.
    fn pass_km(&mut self, view: &RaceView) {
        let last = (self.rules.laps as f64 * self.rules.lap_length() / 1000.0) as usize;
        for l in &view.lines {
            let Some(r) = self.runners.get_mut(&l.id) else {
                continue;
            };
            let km = (((l.s - RACE_LINE) / 1000.0) as usize).min(last - 1);
            while r.place_at_km.len() < km {
                let k = r.place_at_km.len();
                if self.passed.len() == k {
                    self.passed.push((0, view.time));
                }
                let (before, first) = &mut self.passed[k];
                *before += 1;
                r.place_at_km.push(*before);
                r.behind_at_km_s.push(round((view.time - *first) as f64));
            }
        }
    }

    /// Notes a change of leader that lasted, until the first one finishes.
    fn lead(&mut self, view: &RaceView) {
        let Some(first) = view.lines.first() else {
            return;
        };
        if first.finish.is_some() {
            return;
        }
        let (leader, since) = match self.leads {
            Some((id, since)) if id == first.id => (id, since),
            _ => (first.id, view.time),
        };
        self.leads = Some((leader, since));
        if self.led == Some(leader) || view.time - since < LEAD_HELD_S {
            return;
        }
        // The first to lead takes it from nobody.
        if let Some(before) = self.led.replace(leader) {
            self.highlights.push(Highlight {
                t: round(since as f64),
                kind: "lead",
                riders: vec![leader, before],
            });
        }
    }

    /// The race is over: all of it, as JSON.
    pub(crate) fn json(mut self, race: &Race) -> String {
        let view = race.view();
        for (k, l) in view.lines.iter().enumerate() {
            if let Some(r) = self.runners.get_mut(&l.id) {
                r.place = k + 1;
                r.finish_s = l.finish.map(|t| round(t as f64));
                r.left = l.out;
                r.laps_s = race.lap_times(l.id).iter().map(|&t| round(t)).collect();
            }
        }
        if let Some((id, t)) = view.lines.first().and_then(|l| Some((l.id, l.finish?))) {
            self.highlights.push(Highlight {
                t: round(t as f64),
                kind: "finish",
                riders: vec![id],
            });
        }
        self.highlights.sort_by(|a, b| a.t.total_cmp(&b.t));
        let mut runners: Vec<&Runner> = self.runners.values().collect();
        runners.sort_by_key(|r| r.place);
        serde_json::to_string(&Kept {
            laps: self.rules.laps,
            lap_km: self.rules.lap_length() / 1000.0,
            seed: self.seed,
            riding: format!("{RIDING:016x}"),
            runners,
            knock_offs: &self.knock_offs,
            highlights: self.highlights,
        })
        .expect("a summary serializes")
    }
}
