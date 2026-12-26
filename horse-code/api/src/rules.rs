//! The game's rules a horse's code may want to reckon with. The numbers are
//! the game's own (`shared/src/tuning.rs`; `shared` doesn't compile when
//! one differs).

/// Full speed.
pub const GALLOP_SPEED: f32 = 25.0;
pub const CANTER_SPEED: f32 = 15.0;
pub const TROT_SPEED: f32 = 8.0;
/// How far a horse sees along the road.
pub const SIGHT: f32 = 200.0;
/// How late news reaches a horse.
pub const REACTION: f32 = 0.25;
/// Half the road, without its rumble strips.
pub const ROAD_HALF_WIDTH: f32 = 7.0;

pub const BRAKE_STEP: f32 = 0.075;
pub const BRAKE_HOLD: f32 = 0.5;

/// A horse's body: nobody rides through another one.
pub const HORSE_LENGTH: f32 = 2.7;
pub const HORSE_WIDTH: f32 = 0.9;

/// Towed by a horse up to this far ahead (fully 1 to 6 m behind it)…
pub const WAKE_MAX: f32 = 12.0;
/// …and this far to the side of its line (fully up to 0.4).
pub const WAKE_HALF_WIDTH: f32 = 1.6;
pub const SLINGSHOT_MIN_TOW: f32 = 0.3;

/// A kick reaches this far behind and ahead of us, and this far to the side.
pub const SIDE_KICK_BEHIND: f32 = 1.5;
pub const SIDE_KICK_AHEAD: f32 = 0.5;
pub const SIDE_KICK_MIN: f32 = 0.6;
pub const SIDE_KICK_MAX: f32 = 3.0;
/// A Thunder Kick reaches so many times as far to the side.
pub const THUNDER_REACH: f32 = 2.0;

pub const JUMP_AIRTIME: f32 = 0.6;
/// Coming down this close to a rider (along, across) knocks them off.
pub const STOMP_REACH: f32 = 1.2;
pub const STOMP_HALF_WIDTH: f32 = 0.9;

/// Slower than this a rock, tree or boulder only makes us stumble.
pub const ROCK_SAFE_SPEED: f32 = 8.5;
/// Faster than this we may slip in mud.
pub const MUD_SLIP_SPEED: f32 = 13.6;
/// Faster than this we fly off cliffs and ramps.
pub const LAUNCH_MIN_SPEED: f32 = 8.5;
/// Steering more than this as we come down from a flight is a bad landing.
pub const LANDING_STEER: f32 = 0.3;
pub const LASSO_RANGE: f32 = 150.0;
/// How fast cattle charge towards us.
pub const STAMPEDE_SPEED: f32 = 10.0;

pub const STEER_BASE: f32 = 3.0;
pub const STEER_PER_SPEED: f32 = 0.15;
pub const STEER_RESPONSE_SLOW: f32 = 14.0;
pub const STEER_RESPONSE_GALLOP: f32 = 8.0;
pub const CURVE_DRIFT: f32 = 0.66;
pub const RAIN_DRIFT: f32 = 1.2;
pub const RAIN_GRIP: f32 = 0.8;

/// Sideways speed at full steering.
pub fn steer_rate(speed: f32) -> f32 {
    STEER_BASE + STEER_PER_SPEED * speed
}

/// How fast the sideways speed follows the steering, per second.
pub fn steer_response(speed: f32) -> f32 {
    let gallop = (speed / GALLOP_SPEED).min(1.0);
    STEER_RESPONSE_SLOW + (STEER_RESPONSE_GALLOP - STEER_RESPONSE_SLOW) * gallop
}

/// How far to the side full steering surely gets us within the next `ahead`
/// metres.
pub fn steer_reach(speed: f32, ahead: f32) -> f32 {
    steer_rate(speed) * (ahead / speed.max(1.0) - 1.0 / steer_response(speed)).max(0.0)
}

/// How hard bends push us outwards: the push is `speed² × bend × this`, in
/// metres a second of full steering's [`steer_rate`].
pub fn bend_push(rain: bool) -> f32 {
    if rain {
        CURVE_DRIFT * RAIN_DRIFT / RAIN_GRIP
    } else {
        CURVE_DRIFT
    }
}

/// The square root (0 of a negative number).
pub fn sqrt(x: f32) -> f32 {
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    if x == f32::INFINITY {
        return x;
    }
    // Half the exponent is a guess within a few percent; each step doubles
    // the digits that are right.
    let mut root = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    for _ in 0..4 {
        root = 0.5 * (root + x / root);
    }
    root
}
