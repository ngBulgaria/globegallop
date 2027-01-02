//! One rider: speed and braking, steering, kick and jump timing, falling
//! off and running back.
//!
//! [`Rider::step`] moves a single rider by one tick. It is all the client
//! needs to predict its own rider. Everything that involves other riders
//! (where a kick goes, what it hits, landing on someone, trampling,
//! respawning) lives in [`crate::sim`].

use serde::{Deserialize, Serialize};

use crate::contact::Room;
use crate::magic::Spell;
use crate::tuning::*;
use crate::world::{ROAD_EDGE, World, signed_delta};

/// The horse's pace, named from its speed (for animation, sound and rules
/// like "faster than a trot"); riders don't choose it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Gait {
    Walk,
    #[default]
    Trot,
    Canter,
    Gallop,
}

impl Gait {
    pub fn speed(self) -> f32 {
        match self {
            Gait::Walk => WALK_SPEED,
            Gait::Trot => TROT_SPEED,
            Gait::Canter => CANTER_SPEED,
            Gait::Gallop => GALLOP_SPEED,
        }
    }

    /// 0 = walk … 3 = gallop.
    pub fn index(self) -> u8 {
        self as u8
    }

    /// The pace a horse at `speed` m/s shows: halfway between two gaits'
    /// speeds is where one turns into the next.
    pub fn for_speed(speed: f32) -> Gait {
        if speed < (WALK_SPEED + TROT_SPEED) * 0.5 {
            Gait::Walk
        } else if speed < (TROT_SPEED + CANTER_SPEED) * 0.5 {
            Gait::Trot
        } else if speed < (CANTER_SPEED + GALLOP_SPEED) * 0.5 {
            Gait::Canter
        } else {
            Gait::Gallop
        }
    }
}

/// What the player (or a bot) wants this tick. This exact value is sent to
/// the server, so client prediction and the server use the same numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    /// -127 = full left, +127 = full right. While fallen: sideways dodging.
    pub steer: i8,
    /// Buttons pressed this tick: [`Input::KICK`], [`Input::JUMP`],
    /// [`Input::MAGIC`], [`Input::BRAKE`]. A press, not a hold: a button held
    /// down is sent once.
    pub buttons: u8,
}

impl Input {
    pub const KICK: u8 = 1;
    pub const JUMP: u8 = 2;
    /// Casts the held spell.
    pub const MAGIC: u8 = 4;
    /// One pump of the brake (M15 F): the pace drops by `BRAKE_STEP`.
    pub const BRAKE: u8 = 8;

    /// Turns analog steering (-1..1) into the sent value; NaN is no steering.
    pub fn quantize_steer(steer: f32) -> i8 {
        if steer.is_finite() {
            (steer.clamp(-1.0, 1.0) * 127.0).round() as i8
        } else {
            0
        }
    }

    /// Steering as -1..1.
    pub fn steer(&self) -> f32 {
        self.steer.max(-127) as f32 / 127.0
    }

    pub fn pressed(&self, button: u8) -> bool {
        self.buttons & button != 0
    }
}

/// What the sim works out for one rider from the riders around it, before
/// anyone moves. The server sends it with every snapshot so the client
/// predicts with the same values.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Surroundings {
    /// Speed multiplier pulling a lone rider toward the riders ahead (1.0 = none).
    pub pull: f32,
    /// How strongly the wake of a rider ahead tows us: 0 none … 255 full
    /// (dead centre behind them; see `Sim::wake`). Quantized in the sim
    /// itself, so prediction steps with exactly the server's number.
    pub wake: u8,
    /// The room the horses around leave us (M42). Not sent: the client works
    /// it out for every tick it predicts, from the riders it knows.
    #[serde(skip)]
    pub room: Room,
}

impl Surroundings {
    /// The wake as 0..1.
    pub fn wake_strength(&self) -> f32 {
        self.wake as f32 / 255.0
    }
}

impl Default for Surroundings {
    fn default() -> Self {
        Self {
            pull: 1.0,
            wake: 0,
            room: Room::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Mounted,
    /// Thrown off: tumbling, lying stunned, or running back to the horse.
    Fallen,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rider {
    pub id: u32,
    /// The person's position: road position (metres from the start line,
    /// never below 0) and sideways offset from the road centre (metres,
    /// positive = right). Same as the horse while mounted.
    pub s: f64,
    pub x: f32,
    /// Forward speed of the person, m/s (mounted: the horse's speed;
    /// fallen: tumbling speed).
    pub speed: f32,
    /// The pace shown for the current speed.
    pub gait: Gait,
    pub mode: Mode,
    /// The horse (equal to the person while mounted).
    pub horse_s: f64,
    pub horse_x: f32,
    pub horse_speed: f32,
    /// Seconds since falling off.
    pub down_time: f32,
    /// Seconds left lying on the ground (after a fall or being trampled).
    pub stun: f32,
    /// Running toward the horse this tick.
    pub running: bool,
    /// Side kick in progress, `kick_time` seconds since it started.
    pub kicking: bool,
    pub kick_time: f32,
    /// Kick direction: -1 left, +1 right (chosen by the sim when it starts).
    pub kick_side: f32,
    pub kick_cooldown: f32,
    /// In the air, `air_time` seconds since take-off.
    pub airborne: bool,
    pub air_time: f32,
    pub jump_cooldown: f32,
    /// Progress: metres ridden mounted, ever (M15 E). Never reset: falls end
    /// the streak, not this; tumbling, running back to the horse and being
    /// moved (respawns, herds) don't add to it. Laps come from it.
    pub odometer: f64,
    /// The score: points since the last fall (distance, unseats, bounties).
    pub streak: f64,
    /// Riders unseated so far (kicks and landings).
    pub unseats: u32,
    /// The one spell slot: filled by an orb, emptied by casting.
    pub held: Option<Spell>,
    /// Seconds of shield left (0 = none).
    pub shield: f32,
    /// Thunder Kick ready: the next kick gets it.
    pub thunder: bool,
    /// The kick in progress is a Thunder Kick.
    pub kick_thunder: bool,
    /// Seconds of Wind Gallop burst left.
    pub wind: f32,
    /// Seconds of stumbling left (slowed to a walk, no kicks or jumps).
    pub stumble: f32,
    /// Height above the road, metres (jumping or flying off a cliff).
    pub lift: f32,
    /// Flying off a cliff or a ramp: the height (above sea level) of the
    /// lip left…
    pub launch: Option<f32>,
    /// …and the upward speed it was left with, m/s (0 off a cliff).
    pub launch_up: f32,
    /// Seconds of boost left (a good landing, a speed pad or a kick that
    /// knocked someone off)…
    pub boost: f32,
    /// …and how much it raises the target speed (0.25 = +25%).
    pub boost_power: f32,
    /// Slipstream charge, 0..1: fills in a wake; the wake ending with
    /// enough of it fires a slingshot.
    pub tow: f32,
    /// Seconds of slingshot boost left.
    pub slingshot: f32,
    /// Pump brake (M15 F): the share of top speed held back, 0..1. Each
    /// press adds `BRAKE_STEP`; it creeps back to 0 after `brake_hold`.
    pub brake_level: f32,
    /// Seconds the brake level still holds before creeping back.
    pub brake_hold: f32,
    /// Sideways speed, m/s (positive: right): builds up and settles (M41 B,
    /// see [`steer_response`]).
    pub side_speed: f32,
}

/// Bits of [`Rider::effects`].
pub mod effect {
    pub const SHIELD: u8 = 1;
    pub const THUNDER: u8 = 2;
    pub const WIND: u8 = 4;
    pub const STUMBLE: u8 = 8;
    pub const SLINGSHOT: u8 = 16;
    /// The kick in progress is a Thunder Kick (the horse kicks).
    pub const THUNDER_KICK: u8 = 32;
}

/// Things that happened to one rider during [`Rider::step`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepOutcome {
    pub fell_off_road: bool,
    pub remounted: bool,
    pub kick_started: bool,
    /// A kick landed this tick (the tick it started): the sim checks what it hits.
    pub kick_landed: bool,
    pub jumped: bool,
    /// Touched down this tick: the sim checks whether we landed on someone.
    pub landed: bool,
    /// Cast this spell this tick (Vine: the sim drops the vine).
    pub cast: Option<Spell>,
    /// Rode into a rock: thrown off (`hit_rock`) or stumbled.
    pub hit_rock: bool,
    pub rock_stumble: bool,
    /// Left a cliff lip or a ramp at speed and is flying.
    pub launched: bool,
    /// Rode onto a speed pad.
    pub pad: bool,
    /// Rode into the hole of a broken bridge (down in the river).
    pub fell_in_gap: bool,
    /// Left a wake with a tow charge: slung forward.
    pub slingshot: bool,
    /// Came down from a cliff: a good landing (boost) or a bad one (stumble).
    pub good_landing: bool,
    pub bad_landing: bool,
}

/// Sideways steering speed at full lock, m/s.
pub fn steer_rate(speed: f32) -> f32 {
    STEER_BASE + STEER_PER_SPEED * speed
}

/// How fast the sideways speed follows what steering and the bend ask for
/// at `speed`, 1/s: a slow horse turns more nimbly.
pub fn steer_response(speed: f32) -> f32 {
    let gallop = (speed / GALLOP_SPEED).min(1.0);
    STEER_RESPONSE_SLOW + (STEER_RESPONSE_GALLOP - STEER_RESPONSE_SLOW) * gallop
}

/// What is left of the target speed (0.9..1) at `speed` while moving
/// sideways at `side_speed`: hard turns cost some.
pub fn turn_factor(speed: f32, side_speed: f32) -> f32 {
    let share = side_speed.abs() / steer_rate(speed);
    let hard = ((share - TURN_FREE) / (1.0 - TURN_FREE)).clamp(0.0, 1.0);
    let gallop = (speed / GALLOP_SPEED).min(1.0);
    1.0 - TURN_COST * hard * hard * gallop * gallop
}

/// How far to the side full steering surely gets a rider at `speed` within
/// the next `ahead` metres, the turn building up first.
pub fn steer_reach(speed: f32, ahead: f32) -> f32 {
    steer_rate(speed) * (ahead / speed.max(1.0) - 1.0 / steer_response(speed)).max(0.0)
}

/// The boost for a good landing after `flight` seconds in the air off a
/// cliff or ramp: bigger flights, bigger boosts.
pub fn flight_boost(flight: f32) -> f32 {
    let t = ((flight - FLIGHT_SHORT) / (FLIGHT_LONG - FLIGHT_SHORT)).clamp(0.0, 1.0);
    FLIGHT_BOOST_MIN + (FLIGHT_BOOST_MAX - FLIGHT_BOOST_MIN) * t
}

/// Height of a jump `t` seconds after take-off (a parabola), metres.
pub fn jump_height(t: f32) -> f32 {
    let t = t.clamp(0.0, JUMP_AIRTIME);
    4.0 * JUMP_HEIGHT * t * (JUMP_AIRTIME - t) / (JUMP_AIRTIME * JUMP_AIRTIME)
}

impl Rider {
    /// A mounted rider standing still at loop position `s`, lateral offset `x`.
    pub fn new(id: u32, s: f64, x: f32) -> Self {
        Self {
            id,
            s,
            x,
            speed: 0.0,
            gait: Gait::Walk,
            mode: Mode::Mounted,
            horse_s: s,
            horse_x: x,
            horse_speed: 0.0,
            down_time: 0.0,
            stun: 0.0,
            running: false,
            kicking: false,
            kick_time: 0.0,
            kick_side: 1.0,
            kick_cooldown: 0.0,
            airborne: false,
            air_time: 0.0,
            jump_cooldown: 0.0,
            odometer: 0.0,
            streak: 0.0,
            unseats: 0,
            held: None,
            shield: 0.0,
            thunder: false,
            kick_thunder: false,
            wind: 0.0,
            stumble: 0.0,
            lift: 0.0,
            launch: None,
            launch_up: 0.0,
            boost: 0.0,
            boost_power: 0.0,
            tow: 0.0,
            slingshot: 0.0,
            brake_level: 0.0,
            brake_hold: 0.0,
            side_speed: 0.0,
        }
    }

    pub fn is_mounted(&self) -> bool {
        self.mode == Mode::Mounted
    }

    /// The speed the brake allows: top speed less the brake level (before
    /// pull, boosts, mud and the like).
    pub fn pace(&self) -> f32 {
        GALLOP_SPEED * (1.0 - self.brake_level)
    }

    /// At least `gap` seconds since the last brake press that counted (a
    /// thousandth of slack, so float rounding can't cost a tick).
    fn brake_ready(&self, gap: f32) -> bool {
        self.brake_hold <= BRAKE_HOLD - gap + 1e-3
    }

    /// Whether pressing BRAKE now helps hold the speed near `want` m/s, at
    /// most one press every `gap` seconds (bots, and a waiting rider on the
    /// server): the pace, or the speed if a boost or the pull carries the
    /// rider faster, is more than half a metre per second above it.
    pub fn brake_press_for(&self, want: f32, gap: f32) -> bool {
        self.is_mounted() && self.pace().max(self.speed) > want + 0.5 && self.brake_ready(gap)
    }

    /// Tests: holds the pace at `speed` for good (no creeping back).
    #[cfg(test)]
    pub(crate) fn hold_pace(&mut self, speed: f32) {
        self.brake_level = 1.0 - speed / GALLOP_SPEED;
        self.brake_hold = 1.0e6;
    }

    /// Mounted and on the ground: the only state a kick or a landing can unseat.
    pub fn is_grounded_rider(&self) -> bool {
        self.is_mounted() && !self.airborne
    }

    /// Active spell effects as [`effect`] bits (for drawing).
    pub fn effects(&self) -> u8 {
        let mut bits = 0;
        if self.shield > 0.0 {
            bits |= effect::SHIELD;
        }
        if self.thunder || (self.kicking && self.kick_thunder) {
            bits |= effect::THUNDER;
        }
        if self.kicking && self.kick_thunder {
            bits |= effect::THUNDER_KICK;
        }
        if self.wind > 0.0 {
            bits |= effect::WIND;
        }
        if self.stumble > 0.0 {
            bits |= effect::STUMBLE;
        }
        if self.slingshot > 0.0 {
            bits |= effect::SLINGSHOT;
        }
        bits
    }

    /// A kick pressed now would start.
    pub fn can_kick(&self) -> bool {
        self.is_mounted()
            && !self.kicking
            && self.kick_cooldown == 0.0
            && !self.airborne
            && self.stumble == 0.0
    }

    /// A jump pressed now would start.
    pub fn can_jump(&self) -> bool {
        self.is_mounted()
            && !self.airborne
            && !self.kicking
            && self.jump_cooldown == 0.0
            && self.stumble == 0.0
    }

    /// Trips over a vine: slowed to a walk for a moment, no kicks or jumps.
    /// A shield takes a hit and pops; `false` with no shield up.
    pub fn pop_shield(&mut self) -> bool {
        let had = self.shield > 0.0;
        self.shield = 0.0;
        had
    }

    /// Knocked someone off: `points` (unseat points plus bounty) onto the
    /// streak, one more unseat.
    pub fn score_unseat(&mut self, points: f64) {
        self.streak += points;
        self.unseats += 1;
    }

    /// Rode through an orb: the spell fills the slot.
    pub fn pick_up(&mut self, spell: Spell) {
        self.held = Some(spell);
    }

    /// Riding at `speed` (m/s) right now, horse and person, with its gait
    /// (a rider placed into a moving herd).
    pub fn set_pace(&mut self, speed: f32) {
        self.speed = speed;
        self.horse_speed = speed;
        self.gait = Gait::for_speed(speed);
    }

    /// Progress (metres ridden, ever) set from a saved total.
    pub fn set_progress(&mut self, metres: f64) {
        self.odometer = metres;
    }

    /// Trampled while down: back on the ground, stunned.
    pub fn trampled(&mut self) {
        self.stun = TRAMPLE_STUN;
        self.running = false;
    }

    pub fn trip(&mut self) {
        self.stumble = STUMBLE_TIME;
        self.speed = self.speed.min(WALK_SPEED);
    }

    pub fn on_road(&self) -> bool {
        self.x.abs() <= ROAD_EDGE
    }

    /// Far enough off the road that riding (or landing) there too fast
    /// throws the rider ([`OFFROAD_FALL_MARGIN`] past the edge).
    pub fn past_fall_line(&self) -> bool {
        self.x.abs() > ROAD_EDGE + OFFROAD_FALL_MARGIN
    }

    /// The sideways position it settles at when steering lets go now
    /// (against a bend: holds it), in ticks of `dt` seconds.
    pub fn settles_at(&self, dt: f32) -> f32 {
        let slide = 1.0 / steer_response(self.speed) - dt;
        self.x + self.side_speed * slide.max(0.0)
    }

    /// Height above the road (jumping or flying off a cliff), metres.
    pub fn height(&self) -> f32 {
        self.lift
    }

    /// Fell through a broken bridge: horse and rider are in the river, and
    /// the sim gives a new horse after [`GAP_RESPAWN_DELAY`] seconds.
    pub fn fall_in_river(&mut self) {
        self.knock_off();
        self.speed = 0.0;
        self.horse_speed = 0.0;
        self.stun = GAP_RESPAWN_DELAY + 1.0;
        self.down_time = RESPAWN_AFTER - GAP_RESPAWN_DELAY;
    }

    /// Thrown by a Thunder Kick: knocked off and stunned for
    /// [`THUNDER_FALL_STUN`]; the respawn clock gets the extra time too.
    pub fn thunder_knock_off(&mut self) {
        self.knock_off_stunned(THUNDER_FALL_STUN);
    }

    /// Thrown by a herd of cattle: stunned for [`STAMPEDE_FALL_STUN`],
    /// until the herd has gone over (so it doesn't throw you again).
    pub fn trampled_by_herd(&mut self) {
        self.knock_off_stunned(STAMPEDE_FALL_STUN);
    }

    /// Knocked off and stunned for `stun` seconds instead of
    /// [`FALL_STUN`]; the respawn clock gets the extra time too.
    fn knock_off_stunned(&mut self, stun: f32) {
        if !self.is_mounted() {
            return;
        }
        self.knock_off();
        self.stun = stun;
        self.down_time = FALL_STUN - stun;
    }

    /// Raises the target speed by `power` (0.15 = +15%) for `time` seconds;
    /// a boost already running keeps the stronger power and the longer time.
    pub fn give_boost(&mut self, power: f32, time: f32) {
        if self.boost > 0.0 {
            self.boost_power = self.boost_power.max(power);
            self.boost = self.boost.max(time);
        } else {
            self.boost_power = power;
            self.boost = time;
        }
    }

    /// Throws the rider off and ends their streak and active spell effects
    /// (the held spell stays). The horse carries on and slows to a stop.
    pub fn knock_off(&mut self) {
        if !self.is_mounted() {
            return;
        }
        self.mode = Mode::Fallen;
        self.streak = 0.0;
        self.horse_s = self.s;
        self.horse_x = self.x;
        self.horse_speed = self.speed;
        self.down_time = 0.0;
        self.stun = FALL_STUN;
        self.running = false;
        self.kicking = false;
        self.airborne = false;
        self.air_time = 0.0;
        self.lift = 0.0;
        self.launch = None;
        self.launch_up = 0.0;
        self.boost = 0.0;
        self.tow = 0.0;
        self.slingshot = 0.0;
        self.shield = 0.0;
        self.thunder = false;
        self.kick_thunder = false;
        self.wind = 0.0;
        self.stumble = 0.0;
        self.brake_level = 0.0;
        self.brake_hold = 0.0;
        self.side_speed = 0.0;
    }

    /// Puts the rider back on a fresh horse at `s`, `x`, trotting. Keeps the
    /// stats (odometer, unseats) and the held spell; the streak is already gone.
    pub fn respawn(&mut self, s: f64, x: f32) {
        let (odometer, unseats, held) = (self.odometer, self.unseats, self.held);
        *self = Rider::new(self.id, s, x);
        self.speed = TROT_SPEED;
        self.horse_speed = TROT_SPEED;
        self.gait = Gait::Trot;
        self.odometer = odometer;
        self.unseats = unseats;
        self.held = held;
    }

    /// Moves a mounted rider (and horse) to `s`, `x`, riding straight there,
    /// keeping everything else.
    pub fn teleport(&mut self, s: f64, x: f32) {
        self.side_speed = 0.0;
        self.s = s;
        self.x = x;
        self.horse_s = s;
        self.horse_x = x;
    }

    /// Advances the rider by `dt` seconds. `kick_side` (-1 or +1) is where a
    /// kick that starts this tick goes and `around` the pull and slipstream;
    /// the sim works both out from the riders around.
    pub fn step(
        &mut self,
        input: &Input,
        kick_side: f32,
        around: &Surroundings,
        world: &World,
        dt: f32,
    ) -> StepOutcome {
        let mut outcome = self.run_timers(dt);
        if self.is_mounted() {
            self.start_actions(input, kick_side, &mut outcome);
            self.step_mounted(input.steer(), around, world, dt, &mut outcome);
        } else {
            outcome.remounted = self.step_fallen(input.steer(), dt);
        }
        outcome
    }

    /// Kick, jump and spell timers and cooldowns.
    fn run_timers(&mut self, dt: f32) -> StepOutcome {
        let mut outcome = StepOutcome::default();
        self.kick_cooldown = (self.kick_cooldown - dt).max(0.0);
        self.shield = (self.shield - dt).max(0.0);
        self.wind = (self.wind - dt).max(0.0);
        self.stumble = (self.stumble - dt).max(0.0);
        self.boost = (self.boost - dt).max(0.0);
        self.slingshot = (self.slingshot - dt).max(0.0);
        if self.brake_hold > 0.0 {
            self.brake_hold = (self.brake_hold - dt).max(0.0);
        } else {
            self.brake_level = (self.brake_level - BRAKE_RECOVERY * dt).max(0.0);
        }
        if self.kicking {
            self.kick_time += dt;
            if self.kick_time >= KICK_DURATION {
                self.kicking = false;
            }
        }
        if self.airborne {
            self.air_time += dt;
            // Half a tick of slack, so float rounding can't add a tick. A
            // fall off a cliff lands when it reaches the road (see `fly`).
            if self.launch.is_none() && self.air_time + dt * 0.5 >= JUMP_AIRTIME {
                self.airborne = false;
                self.air_time = 0.0;
                self.jump_cooldown = JUMP_COOLDOWN;
                outcome.landed = true;
            }
        } else {
            self.jump_cooldown = (self.jump_cooldown - dt).max(0.0);
        }
        outcome
    }

    /// Pumps the brake, casts the held spell, then starts a kick (it lands
    /// at once) or a jump if pressed and allowed. No kicking in the air, no
    /// jumping mid-kick, neither while stumbling. Brake presses count in the
    /// air too (the slowing starts on landing).
    fn start_actions(&mut self, input: &Input, kick_side: f32, outcome: &mut StepOutcome) {
        if input.pressed(Input::BRAKE) && self.brake_ready(BRAKE_PRESS_GAP) {
            self.brake_level = (self.brake_level + BRAKE_STEP).min(1.0);
            self.brake_hold = BRAKE_HOLD;
        }
        if input.pressed(Input::MAGIC)
            && let Some(spell) = self.held.take()
        {
            match spell {
                Spell::Shield => self.shield = SHIELD_TIME,
                Spell::Thunder => self.thunder = true,
                Spell::Wind => self.wind = WIND_TIME,
                // The sim drops the vine and throws the lasso.
                Spell::Vine | Spell::Lasso => {}
            }
            outcome.cast = Some(spell);
        }
        if input.pressed(Input::KICK) && self.can_kick() {
            self.kicking = true;
            self.kick_time = 0.0;
            self.kick_side = if kick_side < 0.0 { -1.0 } else { 1.0 };
            self.kick_cooldown = KICK_COOLDOWN;
            // A ready Thunder Kick goes into this kick, hit or miss.
            self.kick_thunder = self.thunder;
            self.thunder = false;
            outcome.kick_started = true;
            outcome.kick_landed = true;
        }
        if input.pressed(Input::JUMP) && self.can_jump() {
            self.airborne = true;
            self.air_time = 0.0;
            outcome.jumped = true;
        }
    }

    fn step_mounted(
        &mut self,
        steer: f32,
        around: &Surroundings,
        world: &World,
        dt: f32,
        outcome: &mut StepOutcome,
    ) {
        let in_mud = !self.airborne && world.mud_at(self.s, self.x);
        let wake = around.wake_strength();
        if !self.airborne {
            self.tow_and_slingshot(wake, around.pull, dt, outcome);
            self.change_speed(wake, in_mud, around, dt);
        }
        let was_safe = !self.past_fall_line();
        self.go_sideways(steer, &around.room, world, dt);

        let (from, from_x) = (self.s, self.x);
        self.advance(self.speed * dt);
        self.odometer += (self.speed * dt) as f64;
        self.streak += (self.speed * dt) as f64 * POINTS_PER_METRE;
        self.horse_s = self.s;
        self.horse_x = self.x;
        self.horse_speed = self.speed;

        if self.fly(from, steer, world, outcome)
            || (!self.airborne && self.meet_road(from, from_x, around.pull, world, outcome))
        {
            return;
        }

        // Off the road and past the margin still too fast: thrown.
        if was_safe && self.past_fall_line() && self.speed > SAFE_OFFROAD_SPEED {
            self.knock_off();
            outcome.fell_off_road = true;
        }
    }

    /// Speed eases toward full speed less the brake (pulled toward the
    /// riders ahead, boosted by the slipstream and its slingshot, Wind
    /// Gallop and a good cliff landing, slowed by hard turns and mud, capped
    /// on grass, a walk while stumbling). In the air it holds until landing.
    fn change_speed(&mut self, wake: f32, in_mud: bool, around: &Surroundings, dt: f32) {
        let mut target = self.pace() * around.pull;
        target *= 1.0 + SLIPSTREAM_BOOST * wake;
        if self.slingshot > 0.0 {
            target *= 1.0 + SLINGSHOT_BOOST;
        }
        if self.wind > 0.0 {
            target *= 1.0 + WIND_BOOST;
        }
        if self.boost > 0.0 {
            target *= 1.0 + self.boost_power;
        }
        target *= turn_factor(self.speed, self.side_speed);
        if in_mud {
            target *= MUD_SPEED_FACTOR;
        }
        if self.stumble > 0.0 {
            target = target.min(WALK_SPEED);
        }
        if !self.on_road() {
            target = target.min(OFFROAD_MAX_SPEED);
        }
        let slowing = if self.brake_level > 0.0 {
            BRAKE_DECELERATION
        } else {
            DECELERATION
        };
        let before = self.speed;
        self.speed = if self.speed < target {
            let acceleration = ACCELERATION * (1.0 + WAKE_ACCELERATION * wake);
            (self.speed + acceleration * dt).min(target)
        } else {
            (self.speed - slowing * dt).max(target)
        };
        // The horse ahead in our line: no faster than there is room for.
        let room = &around.room;
        if self.speed > room.speed {
            let held = (before - HOLD_DECELERATION * dt)
                .max(room.speed)
                .min(room.wall);
            self.speed = self.speed.min(held).max(0.0);
        }
        self.gait = Gait::for_speed(self.speed);
    }

    /// Sideways: steering minus the outward push of the bend (none in
    /// the air, so a flight off a ramp on a bend still lands on the road;
    /// stronger in the rain, where steering grips less too).
    fn go_sideways(&mut self, steer: f32, free: &Room, world: &World, dt: f32) {
        let (steering, drift) = if self.airborne {
            (steer * AIR_STEER, 0.0)
        } else {
            let drift = self.speed * self.speed * world.curve_at(self.s) * CURVE_DRIFT;
            if world.rain_at(self.s) {
                (steer * RAIN_GRIP, drift * RAIN_DRIFT)
            } else {
                (steer, drift)
            }
        };
        // It takes the horse a moment (M41 B), in the air too: a jump keeps
        // going the way it was turning.
        let asked = steering * steer_rate(self.speed) - drift;
        self.side_speed += (asked - self.side_speed) * (steer_response(self.speed) * dt).min(1.0);
        let over = self.side_speed * dt;
        // Not into the horse beside us.
        let room = over.clamp(-free.left, free.right);
        if room != over {
            self.side_speed = room / dt;
        }
        self.x += room;
        if self.x.abs() > FIELD_HALF_WIDTH {
            self.x = self.x.clamp(-FIELD_HALF_WIDTH, FIELD_HALF_WIDTH);
            self.side_speed = 0.0;
        }
    }

    /// What lies on the road between `from` and here, on the ground: holes,
    /// speed pads, rocks. Returns `true` if it took the rider off the horse.
    fn meet_road(
        &mut self,
        from: f64,
        from_x: f32,
        pull: f32,
        world: &World,
        outcome: &mut StepOutcome,
    ) -> bool {
        // The hole in a broken bridge: down into the river.
        if world.gap_at(self.s, self.x) {
            self.fall_in_river();
            outcome.fell_in_gap = true;
            return true;
        }

        // Speed pads: a boost and a burst of speed on riding onto one.
        if world.pad_at(self.s, self.x) && !world.pad_at(from, from_x) {
            self.give_boost(BOOST, BOOST_TIME);
            self.speed = (self.speed + PAD_KICK).min(GALLOP_SPEED * (1.0 + BOOST) * pull);
            outcome.pad = true;
        }

        // Rocks: thrown off at speed, a stumble when slow; jumping clears them.
        if world.rock_hit(from, self.s, self.x) {
            if self.speed > ROCK_SAFE_SPEED {
                self.knock_off();
                outcome.hit_rock = true;
                return true;
            }
            if self.stumble == 0.0 {
                self.trip();
                outcome.rock_stumble = true;
            }
        }
        false
    }

    /// The slipstream charge (on the ground): fills in a wake; when the wake
    /// ends with enough of it (and we aren't stumbling) it fires a slingshot
    /// and empties; a smaller charge drains away.
    fn tow_and_slingshot(&mut self, wake: f32, pull: f32, dt: f32, outcome: &mut StepOutcome) {
        if wake > 0.0 {
            self.tow = (self.tow + wake / TOW_FILL_S * dt).min(1.0);
        } else if self.tow >= SLINGSHOT_MIN_TOW && self.stumble == 0.0 {
            self.slingshot = SLINGSHOT_TIME * self.tow;
            self.tow = 0.0;
            let top = GALLOP_SPEED * (1.0 + SLINGSHOT_BOOST) * pull;
            self.speed = (self.speed + SLINGSHOT_KICK).min(top).max(self.speed);
            outcome.slingshot = true;
        } else {
            self.tow = (self.tow - TOW_DRAIN * dt).max(0.0);
        }
    }

    /// Height above the road this tick: a jump's arc, or a flight after
    /// leaving a cliff lip (launching turns a jump into a fall from the lip)
    /// or a ramp (thrown upward) at speed. Lands a launch, judging the
    /// landing by `steer`. Returns `true` if the landing threw the rider off.
    fn fly(&mut self, from: f64, steer: f32, world: &World, outcome: &mut StepOutcome) -> bool {
        if self.launch.is_none()
            && self.speed > LAUNCH_MIN_SPEED
            && let Some(cliff) = world.cliff_crossed(from, self.s)
        {
            self.launch = Some(world.height_at(cliff.s) + self.lift);
            self.launch_up = 0.0;
            self.airborne = true;
            self.air_time = 0.0;
            outcome.launched = true;
        } else if self.launch.is_none()
            && !self.airborne
            && self.speed > LAUNCH_MIN_SPEED
            && let Some(ramp) = world.ramp_crossed(from, self.s, self.x)
        {
            self.launch = Some(world.height_at(ramp.s + ramp.length as f64) + RAMP_HEIGHT);
            self.launch_up = self.speed * RAMP_SLOPE;
            self.airborne = true;
            self.air_time = 0.0;
            outcome.launched = true;
        }
        let Some(lip) = self.launch else {
            self.lift = if self.airborne {
                jump_height(self.air_time)
            } else {
                0.0
            };
            return false;
        };
        let t = self.air_time;
        let above = lip + self.launch_up * t - 0.5 * GRAVITY * t * t;
        let road = world.height_at(self.s);
        // The launch tick itself always flies (at the lip `above` == `road`).
        if above > road || self.air_time == 0.0 {
            self.lift = (above - road).max(0.0);
            return false;
        }
        // Touchdown.
        let flight = self.air_time;
        self.airborne = false;
        self.air_time = 0.0;
        self.launch = None;
        self.launch_up = 0.0;
        self.lift = 0.0;
        self.jump_cooldown = JUMP_COOLDOWN;
        outcome.landed = true;
        if self.past_fall_line() && self.speed > SAFE_OFFROAD_SPEED {
            self.knock_off();
            outcome.fell_off_road = true;
            return true;
        }
        if steer.abs() <= LANDING_STEER {
            self.give_boost(flight_boost(flight), BOOST_TIME);
            outcome.good_landing = true;
        } else {
            self.trip();
            outcome.bad_landing = true;
        }
        false
    }

    /// Returns `true` if the rider got back on the horse.
    fn step_fallen(&mut self, steer: f32, dt: f32) -> bool {
        self.down_time += dt;
        self.running = false;

        // The horse coasts to a stop.
        self.horse_speed = (self.horse_speed - HORSE_STOP_DECELERATION * dt).max(0.0);
        self.horse_s += (self.horse_speed * dt) as f64;

        self.stun = (self.stun - dt).max(0.0);
        if self.speed > 0.0 {
            // Still tumbling forward.
            self.speed = (self.speed - TUMBLE_DECELERATION * dt).max(0.0);
            self.advance(self.speed * dt);
            return false;
        }
        if self.stun > 0.0 {
            return false;
        }

        // Run toward the horse; steering dodges sideways.
        let ds = signed_delta(self.s, self.horse_s);
        let dx = self.horse_x - self.x;
        let dist = (ds * ds + dx * dx).sqrt();
        if dist <= REMOUNT_DISTANCE {
            self.s = self.horse_s;
            self.x = self.horse_x;
            self.mode = Mode::Mounted;
            self.speed = self.horse_speed;
            self.down_time = 0.0;
            return true;
        }
        self.running = true;
        let step = (RUN_SPEED * dt).min(dist);
        self.advance(ds / dist * step);
        self.x = (self.x + dx / dist * step + steer * RUN_DODGE_SPEED * dt)
            .clamp(-FIELD_HALF_WIDTH, FIELD_HALF_WIDTH);
        false
    }

    /// Moves the person `ds` metres along the road (never back past the
    /// start line). Only riding counts as progress (see `step_mounted`).
    fn advance(&mut self, ds: f32) {
        self.s = (self.s + ds as f64).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obstacles::Obstacle;
    use crate::world::Segment;

    const DT: f32 = 1.0 / 20.0;
    const NONE: Surroundings = Surroundings {
        pull: 1.0,
        wake: 0,
        room: FREE,
    };
    const FREE: Room = Room {
        speed: f32::INFINITY,
        wall: f32::INFINITY,
        left: f32::INFINITY,
        right: f32::INFINITY,
    };

    fn straight_world(segments: usize) -> World {
        World::from_segments(vec![
            Segment {
                curve: 0.0,
                height: 0.0
            };
            segments
        ])
    }

    fn run(rider: &mut Rider, input: Input, world: &World, seconds: f32) -> Vec<StepOutcome> {
        (0..(seconds / DT).round() as usize)
            .map(|_| rider.step(&input, 1.0, &NONE, world, DT))
            .collect()
    }

    #[test]
    fn braking_holds_a_speed_without_overshoot_and_names_the_gait() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        for gait in [
            Gait::Walk,
            Gait::Trot,
            Gait::Canter,
            Gait::Gallop,
            Gait::Trot,
            Gait::Walk,
        ] {
            r.hold_pace(gait.speed());
            for _ in 0..100 {
                r.step(&Input::default(), 1.0, &NONE, &w, DT);
                assert!(r.speed <= GALLOP_SPEED);
            }
            assert!((r.speed - gait.speed()).abs() < 1e-4, "{gait:?}");
            assert_eq!(r.gait, gait);
        }
    }

    #[test]
    fn gaits_are_known_by_their_speed() {
        for g in [Gait::Walk, Gait::Trot, Gait::Canter, Gait::Gallop] {
            assert_eq!(Gait::for_speed(g.speed()), g);
        }
        assert_eq!(Gait::for_speed(0.0), Gait::Walk);
        assert_eq!(Gait::for_speed(30.0), Gait::Gallop);
    }

    const BRAKE: Input = Input {
        steer: 0,
        buttons: Input::BRAKE,
    };

    /// Ticks in `seconds`.
    fn ticks(seconds: f32) -> usize {
        (seconds / DT).round() as usize
    }

    #[test]
    fn full_speed_by_default_and_a_brake_press_takes_a_step_off() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        run(&mut r, Input::default(), &w, 6.0);
        assert_eq!(r.speed, GALLOP_SPEED);
        r.step(&BRAKE, 1.0, &NONE, &w, DT);
        assert!((r.brake_level - BRAKE_STEP).abs() < 1e-6);
        assert!((r.pace() - GALLOP_SPEED * (1.0 - BRAKE_STEP)).abs() < 1e-4);
        // The speed comes down to the pace at the braking rate, and stays
        // there while the pace holds.
        run(&mut r, Input::default(), &w, 0.3);
        assert!(
            (r.speed - r.pace()).abs() < 1e-4,
            "{} vs {}",
            r.speed,
            r.pace()
        );
    }

    #[test]
    fn brake_presses_stack_but_holding_and_mashing_do_not() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        // Three presses, 0.1 s apart: three steps.
        for _ in 0..3 {
            r.step(&BRAKE, 1.0, &NONE, &w, DT);
            run(&mut r, Input::default(), &w, BRAKE_PRESS_GAP - DT);
        }
        assert!(
            (r.brake_level - 3.0 * BRAKE_STEP).abs() < 1e-5,
            "{}",
            r.brake_level
        );
        // A press every tick (faster than the gap) counts every other tick at
        // 20 Hz, never every tick.
        let mut r = Rider::new(1, 0.0, 0.0);
        run(&mut r, BRAKE, &w, 0.2);
        assert!(
            (r.brake_level - 2.0 * BRAKE_STEP).abs() < 1e-5,
            "{}",
            r.brake_level
        );
        // Pumping a lot stops the horse, and no further.
        run(&mut r, BRAKE, &w, 4.0);
        assert_eq!(r.brake_level, 1.0);
        assert_eq!(r.speed, 0.0);
    }

    #[test]
    fn the_brake_holds_then_creeps_back_to_full_speed() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        r.step(&BRAKE, 1.0, &NONE, &w, DT);
        let level = r.brake_level;
        // Holds for BRAKE_HOLD…
        for _ in 0..ticks(BRAKE_HOLD) {
            assert_eq!(r.brake_level, level);
            r.step(&Input::default(), 1.0, &NONE, &w, DT);
        }
        // …then creeps back at BRAKE_RECOVERY per second.
        run(&mut r, Input::default(), &w, 0.2);
        let crept = level - r.brake_level;
        assert!(
            (crept - BRAKE_RECOVERY * 0.2).abs() < BRAKE_RECOVERY * DT * 1.01,
            "{crept}"
        );
        run(&mut r, Input::default(), &w, BRAKE_STEP / BRAKE_RECOVERY);
        assert_eq!(r.brake_level, 0.0);
        // The speed follows the pace back up, smoothly, and ends at full.
        run(&mut r, Input::default(), &w, 1.0);
        assert_eq!(r.speed, GALLOP_SPEED);
    }

    #[test]
    fn a_fall_releases_the_brake_and_presses_count_in_the_air() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        r.step(&BRAKE, 1.0, &NONE, &w, DT);
        assert!(r.airborne && r.brake_level > 0.0);
        assert_eq!(r.speed, GALLOP_SPEED, "the slowing waits for the landing");
        r.knock_off();
        assert_eq!((r.brake_level, r.brake_hold), (0.0, 0.0));
        // Fallen: presses do nothing.
        r.step(&BRAKE, 1.0, &NONE, &w, DT);
        assert_eq!(r.brake_level, 0.0);
    }

    #[test]
    fn brake_press_for_holds_a_pace_near_what_is_wanted() {
        let w = straight_world(8000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        let mut seen = (f32::MAX, 0.0f32);
        for tick in 0..ticks(20.0) {
            let buttons = if r.brake_press_for(TROT_SPEED, 0.15) {
                Input::BRAKE
            } else {
                0
            };
            r.step(&Input { steer: 0, buttons }, 1.0, &NONE, &w, DT);
            if tick > ticks(5.0) {
                seen = (seen.0.min(r.speed), seen.1.max(r.speed));
            }
        }
        assert!(
            seen.0 > TROT_SPEED - 2.0 && seen.1 < TROT_SPEED + 1.0,
            "{seen:?}"
        );
        assert!(!r.brake_press_for(GALLOP_SPEED, 0.15));
    }

    #[test]
    fn leaving_the_road_fast_throws_rider_off() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, ROAD_EDGE - 0.5);
        r.speed = CANTER_SPEED;
        r.hold_pace(CANTER_SPEED);
        let steer_right = Input {
            steer: 127,
            ..Default::default()
        };
        let outcomes = run(&mut r, steer_right, &w, 1.0);
        assert!(outcomes.iter().any(|o| o.fell_off_road));
        assert_eq!(r.mode, Mode::Fallen);
    }

    #[test]
    fn trotting_onto_grass_is_safe_but_slow() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, ROAD_EDGE - 0.5);
        r.speed = TROT_SPEED;
        r.hold_pace(TROT_SPEED);
        let steer_right = Input {
            steer: 127,
            ..Default::default()
        };
        let outcomes = run(&mut r, steer_right, &w, 1.0);
        assert!(outcomes.iter().all(|o| !o.fell_off_road));
        assert!(r.is_mounted() && !r.on_road());
        // Full pace on the grass does not go past the grass cap.
        r.brake_level = 0.0;
        run(&mut r, Input::default(), &w, 3.0);
        assert!(r.is_mounted());
        assert_eq!(r.speed, OFFROAD_MAX_SPEED);
    }

    #[test]
    fn fallen_rider_runs_back_and_remounts() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 100.0, 0.0);
        r.speed = GALLOP_SPEED;
        r.knock_off();
        let mut remounted_at = None;
        for i in 1..=200 {
            if r.step(&Input::default(), 1.0, &NONE, &w, DT).remounted {
                remounted_at = Some(i as f32 * DT);
                break;
            }
            assert!(r.horse_s >= r.s, "horse should stay ahead");
        }
        let t = remounted_at.expect("never remounted");
        assert!(t > FALL_STUN && t < RESPAWN_AFTER, "remounted after {t} s");
        assert!(r.is_mounted());
        assert_eq!((r.s, r.x), (r.horse_s, r.horse_x));
    }

    #[test]
    fn rides_on_past_the_end_of_a_short_world_and_far_down_the_road() {
        let w = straight_world(100); // 500 m, then plain road
        let mut r = Rider::new(1, 499.0, 0.0);
        r.speed = GALLOP_SPEED;
        r.step(&Input::default(), 1.0, &NONE, &w, DT);
        assert!(r.s > 499.0 && r.s < 501.0);
        // 5,000 km on, a tick still moves exactly speed * dt.
        let far = 5_000_000.0;
        let mut r = Rider::new(1, far, 0.0);
        r.speed = GALLOP_SPEED;
        r.hold_pace(GALLOP_SPEED);
        r.step(&Input::default(), 1.0, &NONE, &w, DT);
        assert!(((r.s - far) as f32 - GALLOP_SPEED * DT).abs() < 1e-4);
    }

    #[test]
    fn steering_moves_sideways_and_stays_in_field() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.hold_pace(WALK_SPEED);
        let walk = |steer| Input {
            steer,
            ..Default::default()
        };
        run(&mut r, walk(127), &w, 0.5);
        assert!(r.x > 0.5);
        run(&mut r, walk(-127), &w, 30.0);
        assert_eq!(r.x, -FIELD_HALF_WIDTH);
        // -128 is clamped to full left, not past it.
        r.step(&walk(-128), 1.0, &NONE, &w, DT);
        assert_eq!(r.x, -FIELD_HALF_WIDTH);
    }

    #[test]
    fn steering_quantizes_to_i8() {
        assert_eq!(Input::quantize_steer(1.0), 127);
        assert_eq!(Input::quantize_steer(-3.0), -127);
        assert_eq!(Input::quantize_steer(0.5), 64);
        assert_eq!(Input::quantize_steer(f32::NAN), 0);
        let i = Input {
            steer: -128,
            ..Default::default()
        };
        assert_eq!(i.steer(), -1.0);
    }

    fn press(buttons: u8) -> Input {
        Input {
            buttons,
            ..Default::default()
        }
    }

    #[test]
    fn jump_lasts_its_airtime_and_has_a_cooldown() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = TROT_SPEED;
        r.hold_pace(TROT_SPEED);
        let o = r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        assert!(o.jumped && r.airborne);
        let mut air_ticks = 1;
        let mut peak: f32 = 0.0;
        loop {
            let o = r.step(&Input::default(), 1.0, &NONE, &w, DT);
            peak = peak.max(r.height());
            if o.landed {
                break;
            }
            air_ticks += 1;
            assert!(air_ticks < 100);
        }
        let airtime = air_ticks as f32 * DT;
        assert!((airtime - JUMP_AIRTIME).abs() < DT * 0.6, "{airtime}");
        assert!((peak - JUMP_HEIGHT).abs() < 0.05, "{peak}");
        assert_eq!(r.height(), 0.0);
        // Cooldown: pressing again right away does nothing…
        assert!(!r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT).jumped);
        run(&mut r, Input::default(), &w, JUMP_COOLDOWN);
        // …and works once it is over.
        assert!(r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT).jumped);
    }

    #[test]
    fn speed_holds_and_steering_is_weak_in_the_air() {
        let w = straight_world(4000);
        let mut flying = Rider::new(1, 0.0, 0.0);
        flying.speed = CANTER_SPEED;
        flying.hold_pace(WALK_SPEED);
        let mut grounded = flying.clone();
        let jump_right = Input {
            steer: 127,
            buttons: Input::JUMP,
        };
        let right_walk = Input {
            buttons: 0,
            ..jump_right
        };
        flying.step(&jump_right, 1.0, &NONE, &w, DT);
        grounded.step(&right_walk, 1.0, &NONE, &w, DT);
        for _ in 0..5 {
            flying.step(&right_walk, 1.0, &NONE, &w, DT);
            grounded.step(&right_walk, 1.0, &NONE, &w, DT);
        }
        assert!(flying.airborne);
        assert_eq!(flying.speed, CANTER_SPEED);
        assert!(grounded.speed < CANTER_SPEED);
        assert!(flying.x > 0.0 && flying.x < grounded.x * 0.5);
    }

    #[test]
    fn no_kicking_in_the_air_no_jumping_mid_kick() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        assert!(!r.step(&press(Input::KICK), 1.0, &NONE, &w, DT).kick_started);

        let mut r = Rider::new(1, 0.0, 0.0);
        let o = r.step(&press(Input::KICK | Input::JUMP), 1.0, &NONE, &w, DT);
        assert!(o.kick_started && !o.jumped);
    }

    #[test]
    fn a_kick_lands_the_tick_it_is_pressed() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        let o = r.step(&press(Input::KICK), -1.0, &NONE, &w, DT);
        assert!(o.kick_started && o.kick_landed && r.kicking);
        assert_eq!(r.kick_side, -1.0);
        // Only once: the rest is the animation.
        let outs = run(&mut r, Input::default(), &w, KICK_DURATION);
        assert!(outs.iter().all(|o| !o.kick_landed));
        assert!(!r.kicking);
    }

    #[test]
    fn streak_grows_with_distance_and_ends_with_a_fall() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = TROT_SPEED;
        r.hold_pace(TROT_SPEED);
        run(&mut r, Input::default(), &w, 10.0);
        // 80 m at a trot = 8 points.
        assert!((r.streak - 8.0).abs() < 0.05, "{}", r.streak);
        r.unseats = 2;
        r.knock_off();
        assert_eq!(r.streak, 0.0);
        // Tumbling and running back to the horse don't count.
        while !r.step(&Input::default(), 1.0, &NONE, &w, DT).remounted {
            assert_eq!(r.streak, 0.0);
        }
        r.respawn(50.0, 0.0);
        assert_eq!((r.streak, r.unseats), (0.0, 2));
    }

    #[test]
    fn progress_counts_mounted_riding_only_and_survives_falls() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = TROT_SPEED;
        r.hold_pace(TROT_SPEED);
        run(&mut r, Input::default(), &w, 10.0);
        assert!((r.odometer - 80.0).abs() < 0.5, "{}", r.odometer);
        r.speed = GALLOP_SPEED;
        r.knock_off();
        let before = r.odometer;
        // Tumbling forward and running back to the horse don't count.
        while !r.step(&Input::default(), 1.0, &NONE, &w, DT).remounted {}
        assert_eq!(r.odometer, before);
        r.respawn(500.0, 0.0);
        r.teleport(900.0, 0.0);
        assert_eq!(r.odometer, before);
    }

    fn wake(strength: f32) -> Surroundings {
        Surroundings {
            pull: 1.0,
            wake: (strength * 255.0).round() as u8,
            ..NONE
        }
    }

    #[test]
    fn the_slipstream_tows_harder_dead_centre() {
        let w = straight_world(4000);
        let mut centre = Rider::new(1, 0.0, 0.0);
        run_with(&mut centre, Input::default(), &wake(1.0), &w, 8.0);
        assert!((centre.speed - GALLOP_SPEED * (1.0 + SLIPSTREAM_BOOST)).abs() < 1e-4);
        let mut edge = Rider::new(1, 0.0, 0.0);
        run_with(&mut edge, Input::default(), &wake(0.25), &w, 8.0);
        assert!(edge.speed > GALLOP_SPEED + 0.1 && edge.speed < centre.speed - 2.0);

        // Speeding up is quicker in a full wake.
        let mut towed = Rider::new(1, 0.0, 0.0);
        let mut alone = Rider::new(1, 0.0, 0.0);
        run_with(&mut towed, Input::default(), &wake(1.0), &w, 1.0);
        run_with(&mut alone, Input::default(), &NONE, &w, 1.0);
        let expected = ACCELERATION * (1.0 + WAKE_ACCELERATION);
        assert!((towed.speed - expected).abs() < 1e-3, "{}", towed.speed);
        assert!((alone.speed - ACCELERATION).abs() < 1e-3);
    }

    /// Holding a key to one side (-1 or 1), or none (0).
    fn key(side: i8) -> Input {
        Input {
            steer: side * 127,
            ..Default::default()
        }
    }

    fn at_a_gallop(x: f32) -> Rider {
        let mut r = Rider::new(1, 100.0, x);
        r.speed = GALLOP_SPEED;
        r
    }

    #[test]
    fn a_turn_builds_up_and_settles() {
        let w = straight_world(4000);
        let mut r = at_a_gallop(0.0);
        let full = steer_rate(GALLOP_SPEED);
        r.step(&key(1), 1.0, &NONE, &w, DT);
        assert!(r.x > 0.1, "it answers in the tick of the press: {}", r.x);
        assert!(r.side_speed < full * 0.5, "but not all at once");
        let mut before = r.side_speed;
        for _ in 0..7 {
            r.step(&key(1), 1.0, &NONE, &w, DT);
            assert!(r.side_speed > before && r.side_speed < full);
            before = r.side_speed;
        }
        assert!(
            r.side_speed > steer_rate(r.speed) * 0.95,
            "all of it in 0.4 s"
        );
        // Let go: it straightens up, without swinging back.
        let rest = r.settles_at(DT);
        for _ in 0..20 {
            let x = r.x;
            r.step(&key(0), 1.0, &NONE, &w, DT);
            assert!(r.x >= x);
        }
        assert!(r.side_speed < 0.01 * full);
        assert!((r.x - rest).abs() < 0.03, "{} where {rest} was said", r.x);
        // Slowly it turns more nimbly: a greater share of its turn at once.
        let mut slow = Rider::new(1, 100.0, 0.0);
        slow.speed = TROT_SPEED;
        slow.hold_pace(TROT_SPEED);
        slow.step(&key(1), 1.0, &NONE, &w, DT);
        assert!(slow.side_speed > 0.55 * steer_rate(TROT_SPEED));
    }

    #[test]
    fn a_tap_moves_it_as_far_as_its_length_and_a_hold_goes_on() {
        let w = straight_world(4000);
        let full = steer_rate(GALLOP_SPEED);
        let ride = |held: usize| {
            let mut r = at_a_gallop(0.0);
            for t in 0..40 {
                r.step(&key((t < held) as i8), 1.0, &NONE, &w, DT);
            }
            r.x
        };
        for ticks in [1, 2, 4, 8] {
            let far = full * DT * ticks as f32;
            // (A little less for a long one, which slows it down.)
            let short = far - ride(ticks);
            assert!((-0.01..far * 0.05).contains(&short), "{ticks} ticks");
        }
        // Dodging from dead centre of a rock (1.1 m) takes a quarter of a
        // second, one tick more than a horse that turned at once.
        let mut r = at_a_gallop(0.0);
        run(&mut r, key(1), &w, 0.25);
        assert!(r.x > 1.1, "{}", r.x);
    }

    #[test]
    fn a_hard_turn_costs_speed_a_small_one_and_a_held_bend_nothing() {
        let full = steer_rate(GALLOP_SPEED);
        let left = |side: f32| turn_factor(GALLOP_SPEED, side);
        assert_eq!((left(0.0), left(full * TURN_FREE)), (1.0, 1.0));
        assert!((left(full) - (1.0 - TURN_COST)).abs() < 1e-6);
        assert_eq!(left(-full), left(full));
        assert!(left(full * 0.7) > 1.0 - TURN_COST * 0.3, "it grows late");
        assert!(turn_factor(TROT_SPEED, steer_rate(TROT_SPEED)) > 0.98);
        let boosted = GALLOP_SPEED * 1.4;
        let most = turn_factor(boosted, steer_rate(boosted));
        assert!(most > 1.0 - TURN_COST - 1e-6, "never more");

        // Pressing for so many ticks: the slowest it gets, and how long
        // until it is back at full speed.
        let w = straight_world(4000);
        let turn = |held: usize| {
            let mut r = at_a_gallop(0.0);
            let (mut slowest, mut back) = (GALLOP_SPEED, 0.0);
            for t in 0..40 {
                r.step(&key((t < held) as i8), 1.0, &NONE, &w, DT);
                slowest = slowest.min(r.speed);
                if r.speed < GALLOP_SPEED {
                    back = (t + 1 - held.min(t + 1)) as f32 * DT;
                }
            }
            (GALLOP_SPEED - slowest, back)
        };
        assert!(turn(1).0 < 0.05, "a tap: {:?}", turn(1));
        assert!(turn(2).0 < 0.6, "a longer one: {:?}", turn(2));
        let (lost, back) = turn(8);
        assert!((1.5..2.5).contains(&lost), "a swerve: {lost} m/s");
        assert!(back <= 0.7, "back after {back} s");

        // The tightest bend held at full speed, dry: as fast as straight on.
        let curve = 1.0 / 80.0;
        let bend = World::from_segments(vec![Segment { curve, height: 0.0 }; 400]);
        let push = GALLOP_SPEED * GALLOP_SPEED * curve * CURVE_DRIFT;
        let hold = Input {
            steer: Input::quantize_steer(push / full),
            ..Default::default()
        };
        let mut r = at_a_gallop(0.0);
        run(&mut r, hold, &bend, 5.0);
        assert!(r.x.abs() < 0.5 && r.speed == GALLOP_SPEED, "{}", r.speed);
    }

    #[test]
    fn steer_reach_never_promises_too_much() {
        let w = straight_world(4000);
        for speed in [WALK_SPEED, TROT_SPEED, CANTER_SPEED, GALLOP_SPEED] {
            let mut r = Rider::new(1, 100.0, 0.0);
            r.speed = speed;
            r.hold_pace(speed);
            for _ in 0..12 {
                r.step(&key(1), 1.0, &NONE, &w, DT);
                let reach = steer_reach(speed, (r.s - 100.0) as f32);
                assert!(r.x >= reach - 1e-3, "{speed} m/s: {} < {reach}", r.x);
                assert!(r.x < reach + 0.6);
            }
        }
    }

    #[test]
    fn a_jump_keeps_going_the_way_it_was_turning() {
        let w = straight_world(4000);
        let mut r = at_a_gallop(0.0);
        run(&mut r, key(1), &w, 0.5);
        let turning = r.side_speed;
        r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        assert!(r.airborne && r.side_speed > turning * 0.5);
        // Then the weak steering of the air is all there is.
        let mut held = at_a_gallop(0.0);
        held.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        run(&mut held, key(1), &w, JUMP_AIRTIME - 0.1);
        assert!(held.airborne);
        assert!(held.side_speed <= steer_rate(GALLOP_SPEED) * AIR_STEER);
    }

    #[test]
    fn a_fall_a_fresh_horse_a_move_and_the_field_edge_end_a_turn() {
        let w = straight_world(4000);
        let mut turning = at_a_gallop(0.0);
        run(&mut turning, key(1), &w, 0.5);
        assert!(turning.side_speed > 6.0);
        let mut fell = turning.clone();
        fell.knock_off();
        assert_eq!(fell.side_speed, 0.0);
        run(&mut fell, key(1), &w, 2.0);
        assert_eq!(fell.side_speed, 0.0, "running back to the horse");
        let mut fresh = turning.clone();
        fresh.respawn(0.0, 0.0);
        let mut moved = turning.clone();
        moved.teleport(0.0, 0.0);
        assert_eq!((fresh.side_speed, moved.side_speed), (0.0, 0.0));
        let mut out = Rider::new(1, 100.0, FIELD_HALF_WIDTH - 0.1);
        out.speed = WALK_SPEED;
        run(&mut out, key(1), &w, 1.0);
        assert_eq!((out.x, out.side_speed), (FIELD_HALF_WIDTH, 0.0));
    }

    #[test]
    fn every_bend_can_be_held_at_full_gallop_rain_included() {
        // The real rules over the bends and the rain of many lap tracks
        // (without what lies on them), ridden like a person: two keys, and
        // seeing where the horse is 0.2 s late.
        let mut widest = 0.0f32;
        for seed in 1..=100u64 {
            let track = World::laps(seed * 7919, 1);
            let at = |i: usize| i as f64 * 5.0;
            let segments = (0..600).map(|i| Segment {
                curve: track.curve_at(at(i)),
                height: 0.0,
            });
            let wet = (0..600).filter(|&i| track.rain_at(at(i) + 2.5));
            let rain = wet.map(|i| crate::hazards::Rain {
                s: at(i),
                length: 5.0,
            });
            let w =
                World::from_segments(segments.collect()).with_hazards(crate::hazards::Hazards {
                    rain: rain.collect(),
                    ..Default::default()
                });
            let mut r = Rider::new(1, 0.0, 0.0);
            r.speed = GALLOP_SPEED;
            let mut seen = std::collections::VecDeque::from([(0.0, 0.0); 4]);
            while r.s < 2990.0 {
                let (x, side) = seen.pop_front().unwrap();
                let aim: f32 = x + side * 0.35;
                let side = if aim.abs() < 0.9 { 0.0 } else { -aim.signum() };
                r.step(&key(side as i8), 1.0, &NONE, &w, DT);
                seen.push_back((r.x, r.side_speed));
                widest = widest.max(r.x.abs());
                assert!(
                    r.on_road() && r.speed > GALLOP_SPEED * (1.0 - TURN_COST),
                    "seed {seed}: off the road at {:.0} m",
                    r.s
                );
            }
        }
        assert!(widest > 1.0 && widest < 5.5, "swung {widest} m wide");
    }

    #[test]
    fn the_tow_charge_fills_in_a_wake_and_drains_outside() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        run_with(&mut r, Input::default(), &wake(1.0), &w, 1.0);
        assert!((r.tow - 0.5).abs() < 1e-3, "{}", r.tow);
        run_with(&mut r, Input::default(), &wake(1.0), &w, 2.0);
        assert_eq!(r.tow, 1.0);
        // Half strength fills half as fast.
        let mut half = Rider::new(1, 0.0, 0.0);
        run_with(&mut half, Input::default(), &wake(0.5), &w, 1.0);
        assert!((half.tow - 0.25).abs() < 2e-3, "{}", half.tow);
        // Too little for a slingshot: drains away, nothing fires.
        let mut small = Rider::new(1, 0.0, 0.0);
        run_with(&mut small, Input::default(), &wake(1.0), &w, 0.4);
        assert!(small.tow < SLINGSHOT_MIN_TOW);
        let fired = (0..10).any(|_| small.step(&Input::default(), 1.0, &NONE, &w, DT).slingshot);
        assert!(!fired);
        assert_eq!(small.tow, 0.0);
        // A fall loses it.
        run_with(&mut r, Input::default(), &wake(1.0), &w, 1.0);
        r.knock_off();
        assert_eq!((r.tow, r.slingshot), (0.0, 0.0));
    }

    #[test]
    fn leaving_the_wake_with_a_charge_fires_a_slingshot() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        run_with(&mut r, Input::default(), &wake(1.0), &w, 1.0);
        let charge = r.tow;
        let before = r.speed;
        let out = r.step(&Input::default(), 1.0, &NONE, &w, DT);
        assert!(out.slingshot);
        assert_eq!(r.tow, 0.0);
        let top = GALLOP_SPEED * (1.0 + SLINGSHOT_BOOST);
        assert!(
            (r.speed - (before + SLINGSHOT_KICK).min(top)).abs() < 1e-4,
            "{}",
            r.speed
        );
        assert!((r.slingshot - SLINGSHOT_TIME * charge).abs() < 1e-4);
        assert_ne!(r.effects() & effect::SLINGSHOT, 0);
        // The boost holds the higher target speed, then wears off.
        run_with(&mut r, Input::default(), &NONE, &w, 0.6);
        assert!(r.speed > GALLOP_SPEED + 2.0, "{}", r.speed);
        run_with(&mut r, Input::default(), &NONE, &w, 3.0);
        assert!((r.speed - GALLOP_SPEED).abs() < 1e-4);
        assert_eq!(r.effects() & effect::SLINGSHOT, 0);
    }

    #[test]
    fn no_slingshot_while_stumbling_and_a_jump_keeps_the_charge() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        run_with(&mut r, Input::default(), &wake(1.0), &w, 1.0);
        r.trip();
        assert!(!r.step(&Input::default(), 1.0, &NONE, &w, DT).slingshot);

        // Jumping out of the wake: the charge waits in the air (the sim
        // gives no wake there) and fires on landing.
        let mut j = Rider::new(1, 0.0, 0.0);
        j.speed = GALLOP_SPEED;
        run_with(&mut j, Input::default(), &wake(1.0), &w, 1.0);
        let jump = Input {
            buttons: Input::JUMP,
            ..Default::default()
        };
        let charge = j.tow;
        assert!(!j.step(&jump, 1.0, &NONE, &w, DT).slingshot);
        let mut fired_on_landing = false;
        for _ in 0..40 {
            let out = j.step(&Input::default(), 1.0, &NONE, &w, DT);
            if out.slingshot {
                fired_on_landing = !j.airborne;
                break;
            }
            assert!(j.airborne, "fired only after landing");
            assert_eq!(j.tow, charge);
        }
        assert!(fired_on_landing);
    }

    #[test]
    fn pull_raises_the_target_speed() {
        let w = straight_world(4000);
        let pulled = Surroundings { pull: 1.2, ..NONE };
        let mut r = Rider::new(1, 0.0, 0.0);
        r.hold_pace(TROT_SPEED);
        run_with(&mut r, Input::default(), &pulled, &w, 5.0);
        assert!((r.speed - r.pace() * 1.2).abs() < 1e-4);
    }

    fn run_with(r: &mut Rider, input: Input, around: &Surroundings, w: &World, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            r.step(&input, 1.0, around, w, DT);
        }
    }

    fn holding(spell: Spell) -> Rider {
        let mut r = Rider::new(1, 0.0, 0.0);
        r.held = Some(spell);
        r
    }

    #[test]
    fn casting_empties_the_slot_and_needs_a_spell() {
        let w = straight_world(4000);
        let mut r = holding(Spell::Shield);
        let o = r.step(&press(Input::MAGIC), 1.0, &NONE, &w, DT);
        assert_eq!(o.cast, Some(Spell::Shield));
        assert_eq!(r.held, None);
        assert!(r.shield > 0.0);
        let o = r.step(&press(Input::MAGIC), 1.0, &NONE, &w, DT);
        assert_eq!(o.cast, None);
    }

    #[test]
    fn shield_runs_out() {
        let w = straight_world(4000);
        let mut r = holding(Spell::Shield);
        r.step(&press(Input::MAGIC), 1.0, &NONE, &w, DT);
        run(&mut r, Input::default(), &w, SHIELD_TIME - 0.2);
        assert!(r.effects() & effect::SHIELD != 0);
        run(&mut r, Input::default(), &w, 0.3);
        assert_eq!(r.effects() & effect::SHIELD, 0);
    }

    #[test]
    fn bigger_flights_give_bigger_landing_boosts() {
        assert_eq!(flight_boost(0.5), FLIGHT_BOOST_MIN);
        assert_eq!(flight_boost(FLIGHT_SHORT), FLIGHT_BOOST_MIN);
        let mid = flight_boost((FLIGHT_SHORT + FLIGHT_LONG) / 2.0);
        assert!((mid - (FLIGHT_BOOST_MIN + FLIGHT_BOOST_MAX) / 2.0).abs() < 1e-6);
        assert_eq!(flight_boost(2.0), FLIGHT_BOOST_MAX);
        // A stronger boost wins over a running one; a weaker one only
        // keeps it going.
        let mut r = Rider::new(1, 0.0, 0.0);
        r.give_boost(0.15, 2.0);
        r.give_boost(0.30, 1.0);
        assert_eq!((r.boost_power, r.boost), (0.30, 2.0));
        r.give_boost(0.10, 3.0);
        assert_eq!((r.boost_power, r.boost), (0.30, 3.0));
    }

    #[test]
    fn thunder_waits_for_the_next_kick() {
        let w = straight_world(4000);
        let mut r = holding(Spell::Thunder);
        r.step(&press(Input::MAGIC), 1.0, &NONE, &w, DT);
        // No timeout: still ready long after.
        run(&mut r, Input::default(), &w, 30.0);
        assert!(r.thunder);
        r.step(&press(Input::KICK), 1.0, &NONE, &w, DT);
        assert!(!r.thunder && r.kick_thunder && r.kicking);
        assert!(r.effects() & effect::THUNDER != 0);
        run(&mut r, Input::default(), &w, 1.0);
        assert_eq!(r.effects() & effect::THUNDER, 0);
    }

    #[test]
    fn wind_bursts_past_full_speed_for_a_while() {
        let w = straight_world(8000);
        let mut r = holding(Spell::Wind);
        run(&mut r, Input::default(), &w, 6.0);
        r.step(
            &Input {
                buttons: Input::MAGIC,
                ..Input::default()
            },
            1.0,
            &NONE,
            &w,
            DT,
        );
        run(&mut r, Input::default(), &w, 2.5);
        assert!(r.speed > GALLOP_SPEED * 1.2, "{}", r.speed);
        run(&mut r, Input::default(), &w, 3.0);
        assert_eq!(r.speed, GALLOP_SPEED);
    }

    #[test]
    fn a_stumble_slows_to_a_walk_and_blocks_kicks_and_jumps() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        run(&mut r, Input::default(), &w, 4.0);
        r.trip();
        assert_eq!(r.speed, WALK_SPEED);
        assert!(!r.can_kick() && !r.can_jump());
        let o = r.step(&press(Input::KICK | Input::JUMP), 1.0, &NONE, &w, DT);
        assert!(!o.kick_started && !o.jumped);
        run(&mut r, Input::default(), &w, STUMBLE_TIME - 0.2);
        assert!(r.speed <= WALK_SPEED);
        run(&mut r, Input::default(), &w, 1.0);
        assert!(r.speed > WALK_SPEED && r.can_kick());
    }

    #[test]
    fn a_fall_ends_effects_but_keeps_the_held_spell() {
        let w = straight_world(4000);
        let mut r = holding(Spell::Shield);
        r.step(&press(Input::MAGIC), 1.0, &NONE, &w, DT);
        r.thunder = true;
        r.wind = 1.0;
        r.held = Some(Spell::Vine);
        r.knock_off();
        assert_eq!(r.effects(), 0);
        assert_eq!(r.held, Some(Spell::Vine));
        r.respawn(50.0, 0.0);
        assert_eq!(r.held, Some(Spell::Vine));
    }

    // ---- Obstacles and cliffs ---------------------------------------------------

    fn rock_world() -> World {
        straight_world(400).with_obstacles(vec![Obstacle::rock(100.0, 0.0)])
    }

    /// Rides from `s` at `gait` (already at its speed) for `seconds`.
    fn ride(w: &World, s: f64, x: f32, gait: Gait, seconds: f32) -> (Rider, Vec<StepOutcome>) {
        let mut r = Rider::new(1, s, x);
        r.speed = gait.speed();
        r.hold_pace(gait.speed());
        let outs = run(&mut r, Input::default(), w, seconds);
        (r, outs)
    }

    #[test]
    fn a_rock_throws_you_off_at_canter() {
        let (r, outs) = ride(&rock_world(), 90.0, 0.5, Gait::Canter, 1.5);
        assert!(outs.iter().any(|o| o.hit_rock));
        assert!(!r.is_mounted() && r.streak == 0.0);
    }

    #[test]
    fn a_rock_makes_you_stumble_once_at_trot() {
        let (r, outs) = ride(&rock_world(), 95.0, -0.8, Gait::Trot, 2.0);
        assert!(r.is_mounted());
        assert_eq!(outs.iter().filter(|o| o.rock_stumble).count(), 1);
        assert!(!outs.iter().any(|o| o.hit_rock));
        // A rock beside your line does nothing.
        let (_, outs) = ride(&rock_world(), 90.0, 1.5, Gait::Canter, 1.5);
        assert!(!outs.iter().any(|o| o.hit_rock || o.rock_stumble));
    }

    #[test]
    fn jumping_clears_a_rock_and_speed_cannot_skip_one() {
        let w = rock_world();
        let mut r = Rider::new(1, 90.0, 0.0);
        r.speed = CANTER_SPEED;
        r.hold_pace(CANTER_SPEED);
        while r.s < 95.5 {
            r.step(&Input::default(), 1.0, &NONE, &w, DT);
        }
        r.step(
            &Input {
                buttons: Input::JUMP,
                ..Input::default()
            },
            1.0,
            &NONE,
            &w,
            DT,
        );
        let outs = run(&mut r, Input::default(), &w, 1.5);
        assert!(r.is_mounted() && !outs.iter().any(|o| o.hit_rock || o.rock_stumble));
        // At Wind Gallop speed (1.4 m a tick) the rock is still hit.
        let mut r = Rider::new(1, 99.0, 0.0);
        r.speed = GALLOP_SPEED * (1.0 + WIND_BOOST);
        r.wind = WIND_TIME;
        let outs = run(&mut r, Input::default(), &w, 0.3);
        assert!(outs.iter().any(|o| o.hit_rock));
    }

    #[test]
    fn mud_slows_only_inside_the_patch() {
        let w = straight_world(400).with_obstacles(vec![Obstacle::mud(100.0, 200.0, -3.0, 3.0)]);
        // Full speed in the mud: held to 60%.
        let (inside, _) = ride(&w, 110.0, 0.0, Gait::Gallop, 4.0);
        assert_eq!(inside.speed, GALLOP_SPEED * MUD_SPEED_FACTOR);
        let (outside, _) = ride(&w, 110.0, 5.0, Gait::Gallop, 4.0);
        assert_eq!(outside.speed, GALLOP_SPEED);
        // Jumping over mud skips it.
        let mut r = Rider::new(1, 110.0, 0.0);
        r.speed = GALLOP_SPEED;
        r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        assert!(r.airborne && r.speed == GALLOP_SPEED);
    }

    fn cliff_world() -> World {
        straight_world(400).with_cliff(40, 6.0) // lip at 200 m
    }

    /// Rides at canter off the cliff with `steer` in the air; returns the
    /// rider and how long it flew.
    fn fly_off(steer: i8) -> (Rider, f32, StepOutcome, f32) {
        let w = cliff_world();
        let mut r = Rider::new(1, 185.0, -3.0);
        r.speed = CANTER_SPEED;
        r.hold_pace(CANTER_SPEED);
        let (mut flight, mut highest) = (0, 0.0f32);
        loop {
            let i = Input {
                steer: if r.airborne { steer } else { 0 },
                ..Input::default()
            };
            let o = r.step(&i, 1.0, &NONE, &w, DT);
            if r.launch.is_some() || o.launched {
                flight += 1;
                highest = highest.max(r.height());
            }
            if o.landed {
                return (r, flight as f32 * DT, o, highest);
            }
            assert!(r.s < 260.0, "never landed");
        }
    }

    #[test]
    fn leaving_a_cliff_at_speed_flies_for_the_fall_time() {
        let (r, secs, o, highest) = fly_off(0);
        let expected = (2.0 * 6.0 / GRAVITY).sqrt();
        assert!((secs - expected).abs() < 0.1, "{secs} vs {expected}");
        // Highest where the ramp ends, after 0.67 s of falling: 6 - 2.2 m.
        assert!(highest > 3.5 && highest < 4.0, "{highest}");
        // Steering centred: a good landing and a burst of speed.
        assert!(o.good_landing && r.boost > 0.0 && r.height() == 0.0);
        let w = cliff_world();
        let mut r = r;
        run(&mut r, Input::default(), &w, 1.5);
        assert!(r.speed > CANTER_SPEED * 1.1);
    }

    #[test]
    fn steering_hard_on_landing_stumbles() {
        let (r, _, o, _) = fly_off(127);
        assert!(o.bad_landing && !o.good_landing);
        assert!(r.stumble > 0.0 && r.is_mounted());
    }

    #[test]
    fn trotting_rides_down_the_cliff() {
        let w = cliff_world();
        let (r, outs) = ride(&w, 190.0, 0.0, Gait::Trot, 4.0);
        assert!(r.s > 220.0);
        assert!(!outs.iter().any(|o| o.launched || o.landed));
    }

    #[test]
    fn a_speed_pad_boosts_once_on_riding_onto_it() {
        let w = straight_world(400).with_obstacles(vec![Obstacle::pad(100.0, 0.0)]);
        let mut r = Rider::new(1, 95.0, 0.0);
        r.speed = GALLOP_SPEED;
        let outs = run(&mut r, Input::default(), &w, 0.5);
        assert_eq!(outs.iter().filter(|o| o.pad).count(), 1);
        assert!(
            r.boost > 0.0 && r.speed > GALLOP_SPEED + PAD_KICK * 0.8,
            "{}",
            r.speed
        );
        run(&mut r, Input::default(), &w, 1.5);
        assert!(
            (r.speed - GALLOP_SPEED * (1.0 + BOOST)).abs() < 1e-3,
            "{}",
            r.speed
        );
        run(&mut r, Input::default(), &w, BOOST_TIME);
        assert_eq!(r.speed, GALLOP_SPEED);
        // Beside the pad: nothing.
        let mut r = Rider::new(1, 95.0, 2.0);
        assert!(
            run(&mut r, Input::default(), &w, 1.0)
                .iter()
                .all(|o| !o.pad)
        );
    }

    #[test]
    fn a_ramp_throws_you_high_and_far_with_a_boost_on_landing() {
        let w = straight_world(400).with_obstacles(vec![Obstacle::ramp(100.0, 0.0)]);
        let mut r = Rider::new(1, 90.0, 0.0);
        r.speed = GALLOP_SPEED;
        let (mut flight, mut highest, mut launched_at) = (0, 0.0f32, 0.0);
        loop {
            let o = r.step(&Input::default(), 1.0, &NONE, &w, DT);
            if o.launched {
                launched_at = r.s;
            }
            if r.launch.is_some() {
                flight += 1;
                highest = highest.max(r.height());
            }
            if o.landed {
                assert!(o.good_landing && r.boost > 0.0);
                break;
            }
            assert!(r.s < 200.0, "never landed");
        }
        let secs = flight as f32 * DT;
        let up = GALLOP_SPEED * RAMP_SLOPE;
        let expected = (up + (up * up + 2.0 * GRAVITY * RAMP_HEIGHT).sqrt()) / GRAVITY;
        assert!((secs - expected).abs() < 0.1, "{secs} vs {expected}");
        let peak = RAMP_HEIGHT + up * up / (2.0 * GRAVITY);
        assert!((highest - peak).abs() < 0.1, "{highest} vs {peak}");
        assert!(r.s - launched_at > 25.0, "{}", r.s - launched_at);
    }

    #[test]
    fn slow_riders_roll_over_a_ramp_and_jumpers_sail_past_it() {
        let w = straight_world(400).with_obstacles(vec![Obstacle::ramp(100.0, 0.0)]);
        let (_, outs) = ride(&w, 95.0, 0.0, Gait::Trot, 2.0);
        assert!(outs.iter().all(|o| !o.launched));
        // In the air from a jump over the lip: no launch either.
        let mut r = Rider::new(1, 101.0, 0.0);
        r.speed = GALLOP_SPEED;
        r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        let outs = run(&mut r, Input::default(), &w, 0.5);
        assert!(outs.iter().all(|o| !o.launched) && r.launch.is_none());
    }

    #[test]
    fn knock_off_ends_a_jump() {
        let w = straight_world(4000);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.step(&press(Input::JUMP), 1.0, &NONE, &w, DT);
        r.knock_off();
        assert!(!r.airborne && r.height() == 0.0);
    }

    #[test]
    fn right_bend_pushes_rider_left_and_steering_holds_the_line() {
        let k = 1.0 / 150.0; // tightest bend
        let w = World::from_segments(vec![
            Segment {
                curve: k,
                height: 0.0
            };
            400
        ]);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        run(&mut r, Input::default(), &w, 1.0);
        assert!(r.x < -1.0, "x = {}", r.x);
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        let steer_right = Input {
            steer: 127,
            ..Default::default()
        };
        run(&mut r, steer_right, &w, 1.0);
        assert!(r.x > 0.0, "x = {}", r.x);
    }

    #[test]
    fn every_bend_holds_at_full_gallop_but_a_big_boost_needs_braking_for_the_tightest() {
        let w = World::from_segments(vec![
            Segment {
                curve: 1.0 / 80.0, // the tightest bend
                height: 0.0
            };
            400
        ]);
        let steer = |share: f32| Input {
            steer: (127.0 * share) as i8,
            ..Default::default()
        };
        // Full gallop: 80% steering holds the line.
        let mut r = Rider::new(1, 0.0, 0.0);
        r.speed = GALLOP_SPEED;
        run(&mut r, steer(0.8), &w, 3.0);
        assert!(r.x > 0.0 && r.is_mounted(), "x = {}", r.x);
        // Boosted +35%: full lock isn't enough, the bend carries you out.
        let mut r = Rider::new(1, 0.0, 0.0);
        r.give_boost(FLIGHT_BOOST_MAX, 100.0);
        r.speed = GALLOP_SPEED * (1.0 + FLIGHT_BOOST_MAX);
        run(&mut r, steer(1.0), &w, 1.0);
        assert!(r.x < -0.5, "x = {}", r.x);
    }

    #[test]
    fn a_rider_just_off_the_edge_can_steer_back_but_further_out_is_thrown() {
        let w = straight_world(400);
        let out = Input {
            steer: 127,
            ..Default::default()
        };
        let back = Input {
            steer: -127,
            ..Default::default()
        };
        let mut r = Rider::new(1, 0.0, ROAD_EDGE - 0.2);
        r.speed = GALLOP_SPEED;
        while r.x < ROAD_EDGE + 0.5 {
            r.step(&out, 1.0, &NONE, &w, DT);
        }
        assert!(r.is_mounted() && !r.on_road());
        run(&mut r, back, &w, 1.0);
        assert!(r.is_mounted() && r.on_road());
        // Keep going out at speed: thrown past the margin.
        let mut r = Rider::new(1, 0.0, ROAD_EDGE - 0.2);
        r.speed = GALLOP_SPEED;
        let outs = run(&mut r, out, &w, 1.0);
        assert!(outs.iter().any(|o| o.fell_off_road));
        assert!(!r.is_mounted());
    }
}
