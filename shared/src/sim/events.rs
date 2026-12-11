//! What happened in a tick: the events the sim reports (unseats, falls, spells, ...).

use serde::{Deserialize, Serialize};

use crate::hazards::HazardKind;
use crate::magic::Spell;
use crate::rider::StepOutcome;

/// How a rider was knocked off by another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnseatHow {
    Kick,
    /// Came down from a jump on top of them.
    Landing,
    /// Hit by their Fire Rocket.
    Rocket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    KickStarted {
        rider: u32,
    },
    JumpStarted {
        rider: u32,
    },
    /// `by` knocked `victim` off and scored `points` (always
    /// [`UNSEAT_POINTS`]) plus `bounty` (a share of the victim's streak).
    Unseat {
        by: u32,
        victim: u32,
        how: UnseatHow,
        points: u32,
        bounty: u32,
    },
    FellOffRoad {
        rider: u32,
    },
    Trampled {
        rider: u32,
        by: u32,
    },
    Remounted {
        rider: u32,
    },
    Respawned {
        rider: u32,
    },
    /// Rode through an orb and got `spell`.
    SpellPicked {
        rider: u32,
        spell: Spell,
    },
    SpellCast {
        rider: u32,
        spell: Spell,
    },
    /// `rider`'s shield stopped a kick, landing or vine from `by` (and popped).
    ShieldBlocked {
        rider: u32,
        by: u32,
    },
    /// `by`'s Thunder Kick broke `rider`'s shield (an `Unseat` follows).
    ShieldBroken {
        rider: u32,
        by: u32,
    },
    /// `rider` tripped over `by`'s vine.
    Stumbled {
        rider: u32,
        by: u32,
    },
    /// Rode into a rock: thrown off (`thrown`) or stumbled.
    HitRock {
        rider: u32,
        thrown: bool,
    },
    /// Slipped (stumbled) riding too fast through mud.
    Slipped {
        rider: u32,
    },
    /// Flew off a cliff lip or a ramp.
    Launched {
        rider: u32,
    },
    /// Came down from a cliff or ramp: `good` (boost) or a stumble.
    CliffLanding {
        rider: u32,
        good: bool,
    },
    /// Rode onto a speed pad (boost).
    SpeedPad {
        rider: u32,
    },
    /// Left a slipstream with a tow charge: slung forward.
    Slingshot {
        rider: u32,
    },
    /// Hit by a falling tree or boulder as it landed, or rode into one on
    /// the road: thrown off (`thrown`) or stumbled.
    HazardHit {
        rider: u32,
        hazard: HazardKind,
        thrown: bool,
    },
    /// Rode into the hole of a broken bridge.
    FellInGap {
        rider: u32,
    },
    /// `by`'s Fire Rocket missed `rider` (rolled a miss, or they were in
    /// the air or already down when it got there).
    RocketMissed {
        rider: u32,
        by: u32,
    },
}

impl Event {
    /// Does this event involve rider `id` (as either party)?
    pub fn involves(&self, id: u32) -> bool {
        match *self {
            Event::KickStarted { rider }
            | Event::JumpStarted { rider }
            | Event::FellOffRoad { rider }
            | Event::Remounted { rider }
            | Event::Respawned { rider }
            | Event::SpellPicked { rider, .. }
            | Event::SpellCast { rider, .. }
            | Event::HitRock { rider, .. }
            | Event::Slipped { rider }
            | Event::Launched { rider }
            | Event::SpeedPad { rider }
            | Event::Slingshot { rider }
            | Event::HazardHit { rider, .. }
            | Event::FellInGap { rider }
            | Event::CliffLanding { rider, .. } => rider == id,
            Event::Unseat { by, victim, .. } => by == id || victim == id,
            Event::Trampled { rider, by }
            | Event::ShieldBlocked { rider, by }
            | Event::ShieldBroken { rider, by }
            | Event::RocketMissed { rider, by }
            | Event::Stumbled { rider, by } => rider == id || by == id,
        }
    }
}

impl Event {
    /// The events of one rider's own step (`Rider::step`), in a fixed order.
    pub(super) fn from_outcome(rider: u32, o: &StepOutcome, events: &mut Vec<Event>) {
        let flags = [
            (o.kick_started, Event::KickStarted { rider }),
            (o.jumped, Event::JumpStarted { rider }),
            (o.fell_off_road, Event::FellOffRoad { rider }),
            (o.fell_in_gap, Event::FellInGap { rider }),
            (o.remounted, Event::Remounted { rider }),
            (
                o.hit_rock || o.rock_stumble,
                Event::HitRock {
                    rider,
                    thrown: o.hit_rock,
                },
            ),
            (o.pad, Event::SpeedPad { rider }),
            (o.slingshot, Event::Slingshot { rider }),
            (o.launched, Event::Launched { rider }),
            (
                o.good_landing || o.bad_landing,
                Event::CliffLanding {
                    rider,
                    good: o.good_landing,
                },
            ),
        ];
        events.extend(flags.into_iter().filter(|(on, _)| *on).map(|(_, e)| e));
        if let Some(spell) = o.cast {
            events.push(Event::SpellCast { rider, spell });
        }
    }
}
