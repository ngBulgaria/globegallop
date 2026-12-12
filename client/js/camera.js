// How the camera rides (M24 D): leaning into bends, following you sideways a
// moment late, and seeing a little wider at speed. Pure, so Node can test it
// (tests/client/); render.js moves the camera with it.

/// The camera leans into a bend by the lean a rider would need there
/// (speed² × curvature / g) times LEAN_SCALE, at most LEAN_MAX rad (about
/// 3° in the tightest bends at a gallop).
export const LEAN_SCALE = 0.08;
export const LEAN_MAX = 0.05;
export const LEAN_RATE = 3; // 1/s: how fast the lean follows the bend
/// Sideways the camera follows the player at this rate (1/s; 0.2 s behind).
export const SIDE_RATE = 5;
/// At top speed the view is SPEED_FOV degrees wider (from half of top speed,
/// eased), changing at SPEED_FOV_RATE 1/s.
export const SPEED_FOV = 3;
export const SPEED_FOV_RATE = 2;
const G = 9.81;

/// The roll (rad, positive: to the right) for a bend of `curve` (1/m,
/// positive: turning right) at `speed` m/s.
export function bendLean(curve, speed) {
  return Math.max(-LEAN_MAX, Math.min(LEAN_MAX, ((curve * speed * speed) / G) * LEAN_SCALE));
}

/// 0-1: how much wider the view is at `speed` with a top speed of `top`.
export function speedWiden(speed, top) {
  const u = Math.max(0, Math.min(1, (speed / top - 0.5) / 0.5));
  return u * u * (3 - 2 * u);
}

/// `value` moved toward `target` at `rate` (1/s) over `dt` seconds.
export function ease(value, target, rate, dt) {
  return value + (target - value) * (1 - Math.exp(-rate * dt));
}
