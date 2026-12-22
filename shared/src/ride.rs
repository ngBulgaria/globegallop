//! A race and everyone in it: the grid set up and stepped tick by tick, with
//! bots or the featured race's horses riding by themselves and people as they
//! press. The server runs its races through this, and a recording
//! ([`crate::recording`]) is ridden again through it, so both go the same way.

use std::collections::BTreeMap;

use crate::bot::{Bot, BotLevel};
use crate::horses::{HORSE_SKILL, Horse};
use crate::race::{Race, RaceRules};
use crate::rider::{Input, Rider};
use crate::sim::{Event, Sim};

/// Who rides the race's bots.
#[derive(Debug, Clone)]
pub enum Bots {
    /// So many, their skill from the level (a room's race).
    Level(u32, BotLevel),
    /// These horses, in this order: the featured race (see
    /// [`Race::featured`]).
    Horses(Vec<Horse>),
}

/// What somebody pressed in a tick, and the rider a kick went at on their
/// screen.
pub type Pressed = (Input, Option<u32>);

#[derive(Debug, Clone)]
pub struct Ride {
    pub race: Race,
    pub sim: Sim,
    /// By rider id, in grid order (their ids come after the people's).
    pub bots: BTreeMap<u32, Bot>,
}

impl Ride {
    /// The `people` (their rider ids) on the grid in that order, the bots
    /// behind them.
    pub fn new(rules: RaceRules, seed: u32, tick_rate: u32, people: &[u32], bots: &Bots) -> Self {
        let count = match bots {
            Bots::Level(n, _) => *n as usize,
            Bots::Horses(horses) => horses.len(),
        };
        let (mut race, sim) = Race::new(rules, seed as u64, tick_rate, people, count);
        if matches!(bots, Bots::Horses(_)) {
            race = race.featured();
        }
        let ids = sim.riders.iter().map(|r| r.id);
        let bots = (ids.filter(|id| !people.contains(id)).enumerate())
            .map(|(k, id)| {
                let seed = (seed as u64) << 32 | id as u64;
                let bot = match bots {
                    Bots::Level(_, level) => Bot::of_level(seed, *level),
                    Bots::Horses(horses) => {
                        let finish = rules.line(rules.laps);
                        Bot::horse(seed, HORSE_SKILL, horses[k].style(), finish)
                    }
                };
                (id, bot)
            })
            .collect();
        Self { race, sim, bots }
    }

    /// One tick. `pressed` says what a person's rider is given (`None`: a
    /// bot's, or nobody's: it rides straight on).
    pub fn step(&mut self, mut pressed: impl FnMut(&Rider) -> Option<Pressed>) -> Vec<Event> {
        let sim = &self.sim;
        let (inputs, claims): (Vec<_>, Vec<_>) = (sim.riders.iter().enumerate())
            .map(|(i, r)| {
                if let Some(theirs) = pressed(r) {
                    theirs
                } else if let Some(bot) = self.bots.get_mut(&r.id) {
                    (bot.think(sim, i), None)
                } else {
                    (Input::default(), None)
                }
            })
            .unzip();
        self.race.step(&mut self.sim, &inputs, &claims)
    }

    /// Somebody is out of the race (see [`Race::retire`]).
    pub fn retire(&mut self, id: u32) {
        self.race.retire(&mut self.sim, id);
    }
}
