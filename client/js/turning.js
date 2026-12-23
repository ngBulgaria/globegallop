// How a turning horse looks (M41 A), from what every rider's picture has: the
// speed, the sideways speed and the road's bend. Pure, so Node can test it
// (tests/client/); render.js eases toward these and models.js poses the horse.
// The rules of turning are in shared (rider.rs), not here.

/// Steering in shared/src/tuning.rs (a test compares them): full steering
/// moves STEER_BASE + STEER_PER_SPEED × speed sideways (m/s), a bend pushes
/// out CURVE_DRIFT × speed² × curvature.
export const STEER_BASE = 3.0;
export const STEER_PER_SPEED = 0.15;
export const CURVE_DRIFT = 0.66;

/// The horse leans at most this far (rad, 14°): in the tightest bends at a
/// gallop. BEND_LEAN rad for each g the bend pulls (a real rider leans about 1:
/// too wild here), SIDE_LEAN rad for each m/s it moves sideways.
export const LEAN_MAX = 0.245;
const BEND_LEAN = 0.3;
const SIDE_LEAN = 0.026;
const G = 9.81;
/// It points where it goes, at most this far off the road's way (rad).
const YAW_MAX = 0.6;

/// How fast the picture follows (1/s): first the horse's neck and the rider
/// (TURN; back again more gently, SETTLE, or they'd twitch with every tap),
/// then the horse's heading and its lean.
/// The game itself lets a turn build up (M41 B), so those two only smooth
/// its ticks.
export const TURN_RATE = 20;
export const SETTLE_RATE = 8;
/// With nobody steering they still look this much of the way into a bend.
const BEND_LOOK = 0.6;
export const YAW_RATE = 20;
export const LEAN_RATE = 16;

const clamp = (v, most) => Math.max(-most, Math.min(most, v));

/// The lean (rad, positive: to the right) at `speed`, moving `vx` m/s to the
/// right on a road bending `curve` (1/m, positive: right). A bend held well
/// leans fully; drifting out of one is going straighter, so less.
export function leanFor(vx, speed, curve) {
  return clamp((speed * speed * curve * BEND_LEAN) / G + vx * SIDE_LEAN, LEAN_MAX);
}

/// Which way it points (rad from the road's way, positive: left, as three.js
/// turns): where it is really going, so its feet don't slide.
export function yawFor(vx, speed) {
  return clamp(-Math.atan2(vx, Math.max(3, speed)), YAW_MAX);
}

const push = (speed, curve) => CURVE_DRIFT * speed * speed * curve;
const fullSteer = (speed) => STEER_BASE + STEER_PER_SPEED * speed;

/// How hard its rider steers (-1 left to 1 right), from how it moves: what
/// holds it against the bend counts too.
export function steeringOf(vx, speed, curve) {
  return clamp((vx + push(speed, curve)) / fullSteer(speed), 1);
}

/// How far the neck and the rider turn (-1 to 1), their rider steering by
/// `steer`: all the way with full steering, else some way into the bend.
export function lookFor(steer, speed, curve) {
  return steer + (1 - Math.abs(steer)) * BEND_LOOK * clamp(push(speed, curve) / fullSteer(speed), 1);
}

/// How fast they get from `turn` to `target`.
export function turnRate(turn, target) {
  return Math.abs(target) > Math.abs(turn) || target * turn < 0 ? TURN_RATE : SETTLE_RATE;
}
