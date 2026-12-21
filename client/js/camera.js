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

// ---- The broadcast (M30 E3): the race on airace.fun from cameras up high ----

/// Three cameras over the leader (the rider followed), all from above: how
/// far behind (m along the road), how high (m), how far sideways (m; the
/// tower swaps sides at each cut), how far ahead of the leader they look (m)
/// and their field of view (degrees).
export const SHOTS = [
  { name: "Overhead", back: 16, up: 46, side: 0, ahead: 14, fov: 42 },
  { name: "Tower", back: 24, up: 26, side: 30, ahead: 2, fov: 36 },
  { name: "High chase", back: 26, up: 15, side: 0, ahead: 16, fov: 50 },
];
/// On Auto, a cut to the next camera every CUT_S seconds.
export const CUT_S = 9;
/// Each camera zooms slowly in and out: the view this much narrower and
/// wider (a share of its field of view), over ZOOM_S seconds.
export const ZOOM = 0.14;
export const ZOOM_S = 14;
/// How fast a camera settles where it should be (1/s): it drifts after the
/// leader, never jerks; a cut jumps.
export const SETTLE_RATE = 2.5;

/// Which camera, and since when: Auto cuts in turn; picking one holds it.
export class Director {
  constructor() {
    this.auto = true;
    this.index = 0;
    this.since = null; // s, when this shot began (null: a cut on the next shot)
    this.cuts = 0; // shots so far (the tower's side alternates)
  }

  /// The shot at time `t` (s): { ...SHOTS[i], side, fov (zoomed), cut (it
  /// began this frame: jump there, don't drift) }.
  shot(t) {
    let cut = this.since === null;
    if (!cut && this.auto && t - this.since >= CUT_S) {
      this.index = (this.index + 1) % SHOTS.length;
      cut = true;
    }
    if (cut) {
      this.since = t;
      this.cuts++;
    }
    const s = SHOTS[this.index];
    const zoom = 1 + ZOOM * Math.sin(((t - this.since) / ZOOM_S) * 2 * Math.PI);
    const side = this.cuts % 2 === 0 ? -s.side : s.side;
    return { ...s, side, fov: s.fov * zoom, cut };
  }

  /// A camera picked (0-2): held there; or Auto again (null).
  pick(index) {
    this.auto = index === null;
    if (index !== null && index !== this.index) {
      this.index = index;
      this.since = null;
    }
  }
}
