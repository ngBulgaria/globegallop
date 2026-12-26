//! Every gameplay tuning value in one place. Units: metres, seconds, m/s.
//!
//! Changing any of these changes the simulation, so client and server must
//! be rebuilt together (bump `PROTOCOL_VERSION` if old clients would desync).

use crate::world::ROAD_HALF_WIDTH;

// ---- Speed -----------------------------------------------------------------

/// Riders go full speed unless they brake (M15). The gaits are only names
/// for speed ranges now (animation, sound, and rules such as "faster than a
/// trot"): below `TROT_SPEED` it's a walk, and so on.
pub const WALK_SPEED: f32 = 3.0;
pub const TROT_SPEED: f32 = 8.0;
pub const CANTER_SPEED: f32 = 15.0;
/// Top speed, 90 km/h: arcade, not realistic (M37, user: "speed up more the
/// horses"; was 22).
pub const GALLOP_SPEED: f32 = 25.0;
/// Speed cap on the grass beside the road.
pub const OFFROAD_MAX_SPEED: f32 = 6.0;
/// Leaving the road faster than this throws the rider off (trot is safe).
pub const SAFE_OFFROAD_SPEED: f32 = TROT_SPEED + 0.5;
/// Speeding up / slowing down toward the target speed, m/s²; braking
/// slows harder.
pub const ACCELERATION: f32 = 5.0;
pub const DECELERATION: f32 = 7.0;
pub const BRAKE_DECELERATION: f32 = 14.0;
/// Pump brake (M15 F, user decision): each press of BRAKE takes this share
/// of top speed off the pace; presses stack (up to a standstill).
pub const BRAKE_STEP: f32 = 0.075;
/// After the last press the pace holds this long (seconds)…
pub const BRAKE_HOLD: f32 = 0.5;
/// …then creeps back to full speed at this share of top speed per second
/// (slower than `ACCELERATION`, so the speed follows it smoothly).
pub const BRAKE_RECOVERY: f32 = 0.15;
/// Presses closer together than this (seconds) are ignored.
pub const BRAKE_PRESS_GAP: f32 = 0.1;

// ---- Steering --------------------------------------------------------------

/// How strongly bends push the rider outward: sideways drift (m/s) per unit
/// of centripetal acceleration (m/s²). At full gallop every bend can be held,
/// the tightest (80 m) with about 3/4 steering; boosted (about 33 m/s) the
/// tightest need braking to about 30 m/s, and in the rain more (M37: was 0.8
/// at 22 m/s, so bends take as much steering as before; Dec 2026, second
/// "lower its effect": was 1.2; before that 1.6).
pub const CURVE_DRIFT: f32 = 0.66;
/// Leaving the road at speed throws the rider off only once they are this
/// far past its edge (metres onto the grass, where the speed cap already
/// slows them), so a quick correction saves them (Dec 2026; was 0: the
/// edge itself).
pub const OFFROAD_FALL_MARGIN: f32 = 1.0;
/// Riders cannot leave this corridor (road plus grass), metres from centre.
pub const FIELD_HALF_WIDTH: f32 = ROAD_HALF_WIDTH + 8.0;
/// Sideways steering speed at full lock is `STEER_BASE + STEER_PER_SPEED * speed`.
pub const STEER_BASE: f32 = 3.0;
pub const STEER_PER_SPEED: f32 = 0.15;
/// A horse has weight (M41 B, a player: turning felt like sliding; was at
/// once): its sideways speed goes this share of the way to what steering and
/// the bend ask for per second, less at a gallop than standing still (in
/// between, evenly). Steering against a bend is one ask, so bends need no
/// more steering than before, and a tap still moves it just as far.
pub const STEER_RESPONSE_SLOW: f32 = 14.0;
pub const STEER_RESPONSE_GALLOP: f32 = 8.0;
/// A hard turn costs speed (M41 C): the target speed drops by up to
/// `TURN_COST` at a gallop (less when slower, with the square of the speed),
/// for moving sideways faster than the `TURN_FREE` share of what full
/// steering gives. The movement counts, not the button: holding a bend and
/// small taps are free.
pub const TURN_COST: f32 = 0.10;
pub const TURN_FREE: f32 = 0.4;

// ---- Falling, running back, respawning ---------------------------------------

/// A thrown rider tumbles forward, slowing at this rate (m/s²).
pub const TUMBLE_DECELERATION: f32 = 25.0;
/// A riderless horse slows to a stop at this rate (m/s²).
pub const HORSE_STOP_DECELERATION: f32 = 10.0;
/// Seconds lying on the road after a fall before getting up.
pub const FALL_STUN: f32 = 1.0;
/// Running back to the horse (forward) and sideways dodging speed.
pub const RUN_SPEED: f32 = 6.0;
pub const RUN_DODGE_SPEED: f32 = 3.0;
/// Close enough to jump back on, metres.
pub const REMOUNT_DISTANCE: f32 = 1.5;
/// Not back on the horse after this many seconds: respawn elsewhere.
pub const RESPAWN_AFTER: f32 = 5.0;

// ---- Side kick -------------------------------------------------------------

/// A side kick lands the tick it is pressed (M15) and hits a rider beside
/// you or a little behind: at most this far behind you (the horses, 2.7 m
/// long, overlap by more than half; Dec 2026, was 1.2 m and then a 45° cone)…
pub const SIDE_KICK_BEHIND: f32 = 1.5;
/// …and at most this far ahead of you, online too (the lag allowance,
/// [`KICK_LEEWAY`], doesn't add to it): you can only be kicked by a rider
/// beside you or ahead, whom you can see (user, 2026-12-12: "when someone
/// is behind me he can kick me still ... u never understand what happen";
/// was 1.5 m, 2.5 m online)…
pub const SIDE_KICK_AHEAD: f32 = 0.5;
/// …and between these sideways distances on the kicking side (a rider in
/// your line, less than 0.6 m out, is in front or behind, not beside).
pub const SIDE_KICK_MIN: f32 = 0.6;
pub const SIDE_KICK_MAX: f32 = 3.0;
/// Online, a kick names the rider the player kicked at on their screen; the
/// server accepts it while that rider is within the reach plus this much
/// (metres, behind and sideways; not ahead, see [`SIDE_KICK_AHEAD`]), so a
/// little lag rarely costs a kick.
pub const KICK_LEEWAY: f32 = 1.0;
/// Kick animation length.
pub const KICK_DURATION: f32 = 0.4;
/// Seconds between kicks.
pub const KICK_COOLDOWN: f32 = 0.8;

// ---- Jump ------------------------------------------------------------------

/// Time in the air.
pub const JUMP_AIRTIME: f32 = 0.6;
/// Height at the top of the jump, metres.
pub const JUMP_HEIGHT: f32 = 1.0;
/// Seconds after landing before the next jump.
pub const JUMP_COOLDOWN: f32 = 1.2;
/// Fraction of normal steering while in the air.
pub const AIR_STEER: f32 = 0.3;
/// Landing on a mounted rider this close (along / sideways) throws them off.
pub const STOMP_REACH: f32 = 1.2;
pub const STOMP_HALF_WIDTH: f32 = 0.9;

// ---- Trampling -------------------------------------------------------------

/// A mounted rider faster than this tramples fallen riders in their path.
pub const TRAMPLE_MIN_SPEED: f32 = 4.0;
pub const TRAMPLE_REACH: f32 = 1.2;
pub const TRAMPLE_HALF_WIDTH: f32 = 0.9;
/// Seconds a trampled rider lies stunned.
pub const TRAMPLE_STUN: f32 = 1.5;

// ---- Score -------------------------------------------------------------------

/// The streak (the main score) grows by this per metre ridden since the last fall…
pub const POINTS_PER_METRE: f64 = 0.1;
/// …plus this for every rider you unseat…
pub const UNSEAT_POINTS: f64 = 50.0;
/// …plus this share of the victim's streak (the bounty, rounded down).
pub const BOUNTY_FRACTION: f64 = 0.25;
/// Knocking the same player off again counts for your lifetime knock-offs
/// (the leaderboard) only this long (s) after the last time that counted, so
/// friends trading kicks don't climb it. Points and boosts come every time.
pub const UNSEAT_REPEAT_S: f32 = 300.0;

// ---- Slipstream (M15 D) ---------------------------------------------------------
// Riding in the wake of a mounted rider on the ground ahead tows you: the
// strength (0..1) is `side × distance`, the best rider ahead counts.

/// Sideways: full strength within this distance of their line (metres)…
pub const WAKE_CORE: f32 = 0.4;
/// …fading to nothing this far to the side.
pub const WAKE_HALF_WIDTH: f32 = 1.6;
/// Along the road (metres behind them): nothing this close…
pub const WAKE_NEAR: f32 = 0.3;
/// …full strength from here…
pub const WAKE_FULL_FROM: f32 = 1.0;
/// …to here…
pub const WAKE_FULL_TO: f32 = 6.0;
/// …fading to nothing this far back.
pub const WAKE_MAX: f32 = 12.0;
/// Target speed + this share at full strength (+20%), enough to catch them.
pub const SLIPSTREAM_BOOST: f32 = 0.2;
/// Speeding up this much faster at full strength (+50%).
pub const WAKE_ACCELERATION: f32 = 0.5;
/// Seconds of full-strength wake that fill the tow charge (0..1).
pub const TOW_FILL_S: f32 = 2.0;
/// Out of a wake, a charge too small for a slingshot drains this fast (per second).
pub const TOW_DRAIN: f32 = 1.0;
/// The wake ending with at least this charge (on the ground, not stumbling)
/// fires a slingshot…
pub const SLINGSHOT_MIN_TOW: f32 = 0.3;
/// …: + this much speed at once (m/s)…
pub const SLINGSHOT_KICK: f32 = 3.0;
/// …and target speed + this share (+25%)…
pub const SLINGSHOT_BOOST: f32 = 0.25;
/// …for this many seconds × the charge.
pub const SLINGSHOT_TIME: f32 = 1.5;

// ---- Solid horses (M42) ----------------------------------------------------------
// Nobody rides through another horse (user, 2026-12-23: "you need to go around
// him otherwise u slow down"; "start following him"): see `contact.rs`.

/// A horse, nose to tail and across with its rider's legs, metres.
pub const HORSE_LENGTH: f32 = 2.7;
pub const HORSE_WIDTH: f32 = 0.9;
/// Closer to our line than this a horse is in our way: a little less than
/// [`HORSE_WIDTH`], so one ridden along shoulder to shoulder never is.
pub const IN_LINE: f32 = 0.8;
/// Two horses are beside each other (and can't move into one another) while
/// their middles are closer than this along the road: a little less than a
/// horse, so a rider at someone's tail can still steer out.
pub const BESIDE_LENGTH: f32 = 2.2;
/// Riding up to the horse ahead we lose what we are faster by this gently
/// (m/s²), then follow at its speed…
pub const HOLD_GENTLY: f32 = 16.0;
/// …closing up this share of the room left per second at the end.
pub const HOLD_EASE: f32 = 5.0;
/// When it brakes or somebody cuts in we slow down by up to this, m/s².
pub const HOLD_DECELERATION: f32 = 25.0;
/// Into another horse already (landed there), the one behind goes at most
/// this much slower until they are apart, m/s…
pub const HOLD_DROP_BACK: f32 = 3.0;
/// …unless it is this much faster (m/s) and their middles are closer than
/// this (metres; no tail is run into this far in one tick): someone got on
/// their horse right where it was riding, and it rides on.
pub const HOLD_NOT_FROM: f32 = 8.0;
pub const HOLD_NOT_WITHIN: f32 = 1.2;
/// Horses ahead are looked at this far, metres (enough to lose 30 m/s).
pub const HOLD_LOOK: f32 = 30.0;

// ---- Pull toward other riders --------------------------------------------------

/// Beyond this gap to the nearest rider ahead, a rider gets a speed bonus
/// that grows with the gap…
pub const PULL_START: f32 = 20.0;
/// …reaching its maximum at this gap…
pub const PULL_FULL: f32 = 150.0;
/// …of this much (+40%; M15 B, "so you can get ahead when behind").
pub const PULL_MAX: f32 = 0.4;

// ---- Spawning and keeping riders together --------------------------------------

/// Spawning lands this far behind an existing rider…
pub const SPAWN_BEHIND_MIN: f32 = 20.0;
pub const SPAWN_BEHIND_MAX: f32 = 40.0;
/// …of the largest group: the rider with the most others within this distance.
pub const GROUP_RADIUS: f32 = 60.0;
/// Spawn lateral offset range (metres either side of centre).
pub const SPAWN_HALF_WIDTH: f32 = 5.0;
/// With nobody to ride with, a new rider starts this far past the start
/// line (the endless road begins there).
pub const SPAWN_START_MIN: f32 = 60.0;
pub const SPAWN_START_MAX: f32 = 300.0;
/// Spawns and company bots land where no rock or mud blocks their line for
/// this far ahead (trying other lanes, then spots further back).
pub const SPAWN_CLEAR_AHEAD: f32 = 30.0;

// ---- Herds (M15 E) ------------------------------------------------------------------

/// Riders closer than this to the next one along the road ride in the same herd.
pub const HERD_GAP: f32 = 100.0;
/// A herd with a player is topped up with bots to this many riders…
pub const HERD_MIN: usize = 5;
/// …and holds at most this many (extra bots no player can see leave).
pub const HERD_MAX: usize = 10;
/// Offline: a bot this far ahead of or behind the player is summoned back
/// behind the player's herd.
pub const HERD_LEASH: f32 = 2000.0;
/// Bots kept for spectators while no player is online (one herd).
pub const SPECTATOR_HERD: usize = 6;
/// Luck for the back: riders in the back third of a herd of at least this
/// many get the far-behind spell weights…
pub const LUCK_HERD_MIN: usize = 3;
/// …and their mud slip chance times this.
pub const LUCK_SLIP_FACTOR: f32 = 0.5;

// ---- Bot skill (M16 B) -----------------------------------------------------------

// Every bot gets a skill 0..1 when it is made (uniform, from its own RNG, so
// a herd mixes good and weak riders) and rides between the weak value
// (skill 0) and the strong one (skill 1) of each pair below. User: "bots be
// competitive but randomly good or bad at what they do".

/// Share of full steering a bot dares to use in a bend: weak ones brake
/// early and a lot, strong ones carry speed.
pub const BOT_BEND_STEER: (f32, f32) = (0.6, 0.9);
/// How far ahead it looks for bends, in seconds at its speed.
pub const BOT_BEND_LOOK: (f32, f32) = (0.5, 1.0);
/// How far ahead it looks for rocks, mud, trees and boulders, in seconds at
/// its speed (plus 6 m).
pub const BOT_OBSTACLE_LOOK: (f32, f32) = (0.7, 1.2);
/// How long before meeting a charging herd of cattle it starts riding
/// around it, seconds (M23).
pub const BOT_HERD_LOOK: (f32, f32) = (1.8, 4.0);
/// How far it wanders off the line it wants, metres either way.
pub const BOT_WANDER: (f32, f32) = (1.2, 0.0);
/// It tucks in behind riders up to this far ahead (metres)…
pub const BOT_DRAFT_LOOK: (f32, f32) = (8.0, 30.0);
/// …and pulls out for the slingshot once the tow charge reaches this.
pub const BOT_SLING_AT: (f32, f32) = (1.0, 0.6);
/// It steers for orbs, speed pads and ramps up to this far ahead, metres.
pub const BOT_BONUS_LOOK: (f32, f32) = (15.0, 60.0);
/// Chance per tick it casts a spell that would help now…
pub const BOT_CAST_CHANCE: (f32, f32) = (0.02, 0.3);
/// …and it casts anything held this long anyway, seconds.
pub const BOT_HOLD_AT_MOST: (f32, f32) = (3.0, 15.0);
/// Lapses: chance per second of riding `BOT_LAPSE_S` seconds without care
/// (half the correction for bends, no braking, no new look at the road), so
/// weak bots run wide or hit mud now and then.
pub const BOT_LAPSE_PER_S: (f32, f32) = (0.05, 0.0);
pub const BOT_LAPSE_S: f32 = 1.0;
/// Levels a race's creator can pick (M19 D): the skills its bots have, from
/// and to. Medium is the endless road's mix. Over 9 km with 5 bots the first
/// one needs about 362 s (easy), 355 s (medium) or 350 s (hard).
pub const BOT_SKILL_EASY: (f32, f32) = (0.0, 0.3);
pub const BOT_SKILL_MEDIUM: (f32, f32) = (0.0, 1.0);
pub const BOT_SKILL_HARD: (f32, f32) = (0.8, 1.0);

// ---- Magic -------------------------------------------------------------------

/// A row of 1-4 orbs across the road (user, 2026-12-12: "random 1 2 3 or
/// 4 not always 4 and 50% more"; was always 4, and 3 before that) about
/// every this many metres (± jitter)…
/// (was 400 m, then 267 m: 50% more rows each time, user decisions, Dec 2026)
pub const ORB_ROW_SPACING: f32 = 178.0;
pub const ORB_ROW_JITTER: f32 = 44.0;
/// …in as many of these sideways lanes, picked at random.
pub const ORB_LANES: [f32; 4] = [-4.5, -1.5, 1.5, 4.5];
/// Riding this close to an orb (along and sideways) picks it up.
pub const ORB_RADIUS: f32 = 1.0;
/// A taken orb comes back after this many seconds.
pub const ORB_RESPAWN_MIN: f32 = 5.0;
pub const ORB_RESPAWN_MAX: f32 = 8.0;
/// Spell weights `[shield, thunder, wind, vine, lasso]` for an ordinary rider…
pub const SPELL_WEIGHTS: [u32; 5] = [3, 3, 2, 2, 2];
/// …for the leader (top streak in view, at least `LEADER_MIN_STREAK`)…
pub const SPELL_WEIGHTS_LEADER: [u32; 5] = [3, 1, 1, 3, 1];
pub const LEADER_MIN_STREAK: f64 = 100.0;
/// …and for a rider far behind (nearest rider ahead beyond `FAR_BEHIND`).
pub const SPELL_WEIGHTS_BEHIND: [u32; 5] = [1, 1, 6, 1, 1];
pub const FAR_BEHIND: f32 = 150.0;
/// Leaders are judged among riders within this distance.
pub const LEADER_RADIUS: f32 = 200.0;

/// Lasso (Dec 2026; was a Fire Rocket with 40 m): thrown at the nearest rider
/// ahead within this many metres (nobody there: it catches nothing)…
pub const LASSO_RANGE: f32 = 150.0;
/// …catching for sure point blank, and with this chance at the full range
/// (rolled at the throw from the distance)…
pub const LASSO_MIN_CHANCE: f32 = 0.8;
/// …flying at this speed (m/s; render.js has it too), homing on the target; a
/// miss passes this far to its side. Gone after `LASSO_TTL` seconds whatever
/// happens: enough for the full range to a rider with every boost.
pub const LASSO_SPEED: f32 = 90.0;
pub const LASSO_MISS_OFFSET: f32 = 2.5;
pub const LASSO_TTL: f32 = 4.0;

/// Shield: blocks one kick, landing, vine or lasso, or runs out after this long.
pub const SHIELD_TIME: f32 = 6.0;
/// Thunder Kick (the horse kicks) multiplies the kick's sideways reach by
/// this; the reach along stays [`SIDE_KICK_BEHIND`] / [`SIDE_KICK_AHEAD`] (beside only, Dec 2026).
pub const THUNDER_REACH: f32 = 2.0;
/// A rider thrown by a Thunder Kick lies stunned this long (instead of
/// [`FALL_STUN`]).
pub const THUNDER_FALL_STUN: f32 = 2.5;
/// Wind Gallop: this speed bonus (+30%) for this long.
pub const WIND_BOOST: f32 = 0.3;
pub const WIND_TIME: f32 = 3.0;
/// Vine Trap: dropped this far behind the caster, lasts this long…
pub const VINE_DROP_BEHIND: f32 = 2.0;
pub const VINE_TIME: f32 = 20.0;
/// …and trips the first rider passing within this distance along / sideways.
pub const VINE_REACH: f32 = 1.0;
pub const VINE_HALF_WIDTH: f32 = 1.2;
/// A stumble: slowed to a walk, no kicking or jumping, for this long.
pub const STUMBLE_TIME: f32 = 1.0;

// ---- Obstacles and cliffs -------------------------------------------------------

/// Rocks: drawn this wide either side of their centre; riders within
/// `ROCK_HIT_HALF_WIDTH` sideways and `ROCK_REACH` along hit them.
pub const ROCK_HALF_WIDTH: f32 = 0.7;
pub const ROCK_HIT_HALF_WIDTH: f32 = 1.1;
pub const ROCK_REACH: f32 = 0.6;
/// Hitting a rock faster than this throws you off; slower, you stumble.
pub const ROCK_SAFE_SPEED: f32 = TROT_SPEED + 0.5;
/// Mud patches: length and width ranges, metres.
pub const MUD_LENGTH_MIN: f32 = 15.0;
pub const MUD_LENGTH_MAX: f32 = 40.0;
pub const MUD_WIDTH_MIN: f32 = 3.0;
pub const MUD_WIDTH_MAX: f32 = 8.0;
/// In mud: target speed times this.
pub const MUD_SPEED_FACTOR: f32 = 0.6;
/// Faster than this in mud (full speed there is 15) slips (a stumble)
/// this often on average, per second: brake a little to stay safe (M37: was
/// 12 at 22 m/s, the same share of full speed).
pub const MUD_SLIP_SPEED: f32 = 13.6;
pub const MUD_SLIPS_PER_S: f32 = 0.25;

/// One cliff in every 3 km stretch of road (chunk): a long straight for it
/// comes after the bend in progress `CLIFF_AT_*` metres into the stretch,
/// so cliffs are about 2-4 km apart. It drops 4-10 m over
/// `CLIFF_DROP_SEGMENTS` segments after a flat lip.
pub const CLIFF_AT_MIN: f32 = 1000.0;
pub const CLIFF_AT_MAX: f32 = 1500.0;
pub const CLIFF_DROP_MIN: f32 = 4.0;
pub const CLIFF_DROP_MAX: f32 = 10.0;
/// Leaving a cliff lip faster than this launches you into the air.
pub const LAUNCH_MIN_SPEED: f32 = TROT_SPEED + 0.5;
/// Falling acceleration after a launch, m/s².
pub const GRAVITY: f32 = 9.8;
/// Landing a launch with steering within this (fraction of full lock) is a
/// good landing: a boost. Steering harder: a stumble.
pub const LANDING_STEER: f32 = 0.3;
/// A boost (good landing, speed pad) raises the target speed this much
/// (+25%) for this long.
pub const BOOST: f32 = 0.25;
pub const BOOST_TIME: f32 = 2.5;
/// A good landing from a cliff or ramp boosts by its time in the air
/// (Dec 2026): `FLIGHT_BOOST_MIN` (+15%) after `FLIGHT_SHORT` seconds or
/// less, up to `FLIGHT_BOOST_MAX` (+35%) after `FLIGHT_LONG` or more, for
/// `BOOST_TIME`. (Flights last 0.8-1.7 s; ordinary jumps give no boost.)
pub const FLIGHT_BOOST_MIN: f32 = 0.15;
pub const FLIGHT_BOOST_MAX: f32 = 0.35;
pub const FLIGHT_SHORT: f32 = 0.8;
pub const FLIGHT_LONG: f32 = 1.5;
/// Knocking someone off with a kick boosts you this much (+15%) for this
/// long; a Thunder Kick twice as much (Dec 2026).
pub const KICK_BOOST: f32 = 0.15;
pub const KICK_BOOST_TIME: f32 = 2.0;

// ---- Speed pads and ramps (M15 B) ----------------------------------------------

/// A speed pad: a strip on the road this long and wide. Riding over it on
/// the ground gives a boost and this much speed at once (m/s).
pub const PAD_LENGTH: f32 = 5.0;
pub const PAD_WIDTH: f32 = 2.6;
pub const PAD_KICK: f32 = 4.0;
/// A ramp: a wedge this long, wide and high at its lip. Leaving the lip
/// faster than `LAUNCH_MIN_SPEED` launches you upward at `RAMP_SLOPE` ×
/// your speed (at full speed about 1.4 s in the air, 3.2 m up, 36 m on;
/// boosted 1.7 s, 54 m).
pub const RAMP_LENGTH: f32 = 4.0;
pub const RAMP_WIDTH: f32 = 3.0;
pub const RAMP_HEIGHT: f32 = 1.2;
pub const RAMP_SLOPE: f32 = 0.25;
/// Pads and ramps go in the gaps between rocks and mud, one every
/// `BONUS_GAP_*` metres, this share of them ramps; a ramp needs
/// `RAMP_RUNOUT` metres free after it to land in.
pub const BONUS_GAP_MIN: f32 = 110.0;
pub const BONUS_GAP_MAX: f32 = 240.0;
pub const RAMP_SHARE: f32 = 0.35;
pub const RAMP_RUNOUT: f32 = 60.0;
/// They keep this far from rocks and mud.
pub const BONUS_CLEAR: f32 = 20.0;

/// Obstacle layout: calm stretches (none) alternate with busy ones (one
/// obstacle every `OBSTACLE_GAP_*` metres)…
pub const CALM_MIN: f32 = 300.0;
pub const CALM_MAX: f32 = 600.0;
pub const BUSY_MIN: f32 = 150.0;
pub const BUSY_MAX: f32 = 300.0;
pub const OBSTACLE_GAP_MIN: f32 = 15.0;
pub const OBSTACLE_GAP_MAX: f32 = 40.0;
/// …of which this share are rocks (the rest mud).
pub const ROCK_SHARE: f32 = 0.6;
/// Kept clear: the start, after hill crests, near orb rows, around cliffs.
pub const START_CLEAR: f32 = 200.0;
pub const CREST_CLEAR: f32 = 40.0;
pub const ORB_CLEAR: f32 = 15.0;
pub const CLIFF_CLEAR_BEFORE: f32 = 30.0;
pub const CLIFF_CLEAR_AFTER: f32 = 100.0;
/// Wherever there are obstacles, at least this much road width stays free.
pub const CLEAR_LINE: f32 = 3.0;

// ---- Hazards (M15 C) -------------------------------------------------------------

/// Falling trees (steppe, forest, snow) stand beside the road every
/// `TREE_SPACING_*` metres; rockfall sites (desert, snow) every
/// `ROCKFALL_SPACING_*`.
pub const TREE_SPACING_MIN: f32 = 300.0;
pub const TREE_SPACING_MAX: f32 = 700.0;
pub const ROCKFALL_SPACING_MIN: f32 = 400.0;
pub const ROCKFALL_SPACING_MAX: f32 = 900.0;
/// A site goes off when a mounted rider comes this close (per site, metres)…
pub const HAZARD_TRIGGER_MIN: f32 = 55.0;
pub const HAZARD_TRIGGER_MAX: f32 = 75.0;
/// …falls for this long (crushing riders under it as it lands), lies on the
/// road this long, then the site is clear and re-arms after this long.
pub const HAZARD_FALL_TIME: f32 = 1.4;
pub const HAZARD_DOWN_TIME: f32 = 12.0;
pub const HAZARD_REARM_TIME: f32 = 25.0;
/// A tree stands this far outside the road edge and falls across it; its
/// trunk is this long and hits within `TRUNK_REACH` along (like a rock:
/// thrown above `ROCK_SAFE_SPEED`, a stumble below, jumping clears it).
pub const TREE_ROOT_OUT: f32 = 1.5;
pub const TREE_LENGTH: f32 = 10.0;
pub const TRUNK_REACH: f32 = 0.6;
/// Rockfall: this many boulders land within this stretch (each a rock).
pub const ROCKFALL_MIN: usize = 3;
pub const ROCKFALL_MAX: usize = 5;
pub const ROCKFALL_SPREAD: f32 = 14.0;
/// Hazard sites keep this far from rocks, mud, pads and ramps.
pub const HAZARD_CLEAR: f32 = 25.0;

/// Rain stretches (not in the desert): one every `RAIN_SPACING_*` metres,
/// `RAIN_LENGTH_*` long. In the rain bends push `RAIN_DRIFT` times harder
/// and steering grips `RAIN_GRIP` as well. At full gallop every bend can
/// still be held; boosted, the tightest need the brake (Dec 2026, M19: was
/// 1.8, full steering not enough on 1 lap track in 10).
pub const RAIN_SPACING_MIN: f32 = 2500.0;
pub const RAIN_SPACING_MAX: f32 = 4500.0;
pub const RAIN_LENGTH_MIN: f32 = 500.0;
pub const RAIN_LENGTH_MAX: f32 = 1000.0;
pub const RAIN_DRIFT: f32 = 1.2;
pub const RAIN_GRIP: f32 = 0.8;

/// Broken bridges: a river across the road every `BRIDGE_SPACING_*` metres;
/// the bridge has a hole `GAP_LENGTH_*` long across everything but a beam
/// `BEAM_WIDTH` wide. Riding into the hole drops you in the river: a new
/// horse after `GAP_RESPAWN_DELAY` seconds.
pub const BRIDGE_SPACING_MIN: f32 = 2000.0;
pub const BRIDGE_SPACING_MAX: f32 = 3500.0;
pub const GAP_LENGTH_MIN: f32 = 6.0;
pub const GAP_LENGTH_MAX: f32 = 9.0;
pub const BEAM_WIDTH: f32 = 1.4;
/// The deck reaches this far before and after the hole; nothing else on
/// the road within `BRIDGE_CLEAR_BEFORE` / `_AFTER` of the hole.
pub const BRIDGE_DECK: f32 = 12.0;
pub const BRIDGE_CLEAR_BEFORE: f32 = 70.0;
pub const BRIDGE_CLEAR_AFTER: f32 = 30.0;
pub const GAP_RESPAWN_DELAY: f32 = 1.5;

// ---- Cattle stampedes (M23) ------------------------------------------------------

/// A herd of cattle grazes beside the road every `STAMPEDE_SPACING_*`
/// metres (user: "often, every 1 km"), on one side, and covers half or two
/// thirds of the road (`STAMPEDE_WIDE_CHANCE`: two thirds) once it runs.
pub const STAMPEDE_SPACING_MIN: f32 = 700.0;
pub const STAMPEDE_SPACING_MAX: f32 = 1100.0;
pub const STAMPEDE_WIDE_CHANCE: f32 = 0.5;
/// The first mounted rider this close before the herd (per herd, metres;
/// user: "must come out of nowhere and you have to react fast", was 160)
/// sets it off: it charges down the road against the riders at
/// `STAMPEDE_SPEED` for `STAMPEDE_RUN_TIME`, then leaves the road over
/// `STAMPEDE_LEAVE_TIME` (harmless then), and the spot re-arms
/// `STAMPEDE_REARM_TIME` later.
pub const STAMPEDE_TRIGGER_MIN: f32 = 60.0;
pub const STAMPEDE_TRIGGER_MAX: f32 = 110.0;
/// A herd never sets off on top of anyone: it waits while a rider is within
/// this before its spot (over a second at full speed against it) or inside
/// where it appears (fixed after a code review, Dec 2026: a herd re-arming as
/// riders passed it threw them off on the spot).
pub const STAMPEDE_CLEAR_START: f32 = 40.0;
pub const STAMPEDE_SPEED: f32 = 10.0;
pub const STAMPEDE_RUN_TIME: f32 = 25.0;
pub const STAMPEDE_LEAVE_TIME: f32 = 2.0;
pub const STAMPEDE_REARM_TIME: f32 = 30.0;
/// The herd is this deep along the road. A mounted rider inside it (on the
/// ground or in the air: it can't be jumped) is thrown off.
pub const STAMPEDE_DEPTH: f32 = 18.0;
/// Sideways, a rider within this of the herd's band is hit (half a horse).
pub const STAMPEDE_HIT_MARGIN: f32 = 0.4;
/// A rider thrown by a herd lies stunned this long (instead of
/// [`FALL_STUN`]): the herd has gone over by then.
pub const STAMPEDE_FALL_STUN: f32 = 2.5;
/// Nobody gets a fresh horse in the path of a charging herd this close.
pub const SPAWN_HERD_CLEAR: f32 = 150.0;

// ---- Races (M19) ----------------------------------------------------------------

/// Laps and lap length (in 3 km road chunks) a race can have, and the most
/// it can come to altogether, metres.
pub const RACE_LAPS_MAX: u32 = 10;
pub const RACE_LAP_CHUNKS_MAX: u32 = 4;
pub const RACE_DISTANCE_MAX: f64 = 60_000.0;
/// Riders on the grid at most, bots included.
pub const RACE_RIDERS_MAX: usize = 12;
/// The start and finish line is this far into the lap (metres), so the grid
/// behind it is on the road too.
pub const RACE_LINE: f64 = 40.0;
/// The grid: rows of these lanes (the pole first), far enough apart that
/// nobody can be kicked off at GO; the front row this far behind the line,
/// the next ones this far behind each other.
pub const RACE_GRID_LANES: [f32; 4] = [-1.6, 1.6, -4.8, 4.8];
pub const RACE_GRID_FRONT: f64 = 4.0;
pub const RACE_GRID_ROW: f64 = 8.0;
/// Seconds on the grid before GO.
pub const RACE_COUNTDOWN: f32 = 5.0;
/// The race ends this long after the first player finishes (seconds);
/// whoever is still riding is placed by road position.
pub const RACE_END_AFTER: f32 = 60.0;
/// A race ends after this many seconds per km whatever happens (riding one
/// takes about 40), so players who stopped playing can't keep it open.
pub const RACE_LIMIT_PER_KM: f32 = 180.0;
/// A rider who finished rides on this long (seconds), then is gone.
pub const RACE_ROLL_OUT: f32 = 5.0;
/// The pull toward riders ahead in a race (half of [`PULL_MAX`], so a lead
/// is worth something).
pub const RACE_PULL_MAX: f32 = 0.2;

// ---- The featured race (M30 A) ----------------------------------------------------

/// Horses in every featured race: the stable's AI horses, people in some of
/// their places.
pub const FEATURED_HORSES: usize = 12;
/// How late what others do and hazards going off reach a horse that rides by
/// code of its own, in ticks (0.25 s): about as late as a person would react.
pub const HORSE_REACTION: usize = 5;
/// Places for people, at most (so at least 6 AI horses ride).
pub const FEATURED_SEATS: usize = 6;
/// A race starts every this many seconds, around the clock (user,
/// 2026-12-21: "switch to race every 30 min").
pub const FEATURED_EVERY_S: i64 = 30 * 60;
/// Races on the schedule: the next 24 hours.
pub const FEATURED_AHEAD: usize = (24 * 3600 / FEATURED_EVERY_S) as usize;
/// The longest a featured race can be, km (its length is drawn from every
/// allowed laps × lap km up to this; user, 2026-12-21: "cap it up to 12km").
pub const FEATURED_KM_MAX: u32 = 12;
/// Seats close and the field is fixed this long before the start, seconds.
pub const FEATURED_FIELD_FIXED_S: u32 = 600;
/// A featured race ends this long after GO whatever happens, seconds, so it
/// is over, results and all, before the next one's field is fixed (12 km take
/// about 8 min; the next field is fixed 20 min after the start).
pub const FEATURED_LIMIT_S: f32 = 15.0 * 60.0;

// ---- Play money and bets on the featured race (M30 D) -----------------------------

/// Coins a wallet starts with.
pub const BET_START_COINS: i64 = 1000;
/// Once a day (UTC) a wallet with less is topped up to this.
pub const BET_TOPUP_COINS: i64 = 100;
/// The house's margin: a coefficient pays this share less than the chance
/// it was worked out from would be worth.
pub const BET_MARGIN: f32 = 0.08;
/// The odds go by the runners' places in this many of the last featured races
/// (about two days).
pub const BET_FORM_RACES: usize = 100;
/// A runner counts as having ridden this many average races besides its own,
/// so a new horse or person starts even and one race doesn't swing it.
pub const BET_PRIOR_RACES: f32 = 10.0;
/// Coins the house owes on an outcome (stakes × coefficients of the bets on
/// it) that make its chance count double: money shortens what it pays.
pub const BET_LIQUIDITY: f32 = 5000.0;
/// Money shortens a coefficient to a third at most; it never lengthens one.
pub const BET_SHORTEN_MAX: f32 = 3.0;
/// Coefficients stay within these.
pub const BET_COEF_MIN: f32 = 1.01;
pub const BET_COEF_MAX: f32 = 1000.0;
