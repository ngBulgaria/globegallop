// How the camera rides (M24 D): leaning into bends, following you sideways a
// moment late, and seeing wider at speed. Pure, so Node can test it
// (tests/client/); cameras.js moves the camera with it.

/// The camera leans into a bend by the lean a rider would need there
/// (speed² × curvature / g) times LEAN_SCALE, at most LEAN_MAX rad (about
/// 3° in the tightest bends at a gallop).
export const LEAN_SCALE = 0.08;
export const LEAN_MAX = 0.05;
export const LEAN_RATE = 3; // 1/s: how fast the lean follows the bend
/// Your own steering adds at most this much (rad, 1.5°, at a gallop), and
/// together they never lean more than LEAN_ALL (4°): enough to feel the turn,
/// not to get sick from it (M41 A).
export const STEER_LEAN = 0.026;
export const LEAN_ALL = 0.07;
/// Sideways the camera follows the player at this rate (1/s; 0.25 s behind;
/// M41 A: was 5), and where it looks at this one (was at once).
export const SIDE_RATE = 4;
export const LOOK_RATE = 8;
/// At top speed the view is SPEED_FOV degrees wider (from half of top speed,
/// eased), changing at SPEED_FOV_RATE 1/s (M37: was 3, more of a rush now).
export const SPEED_FOV = 6.5;
export const SPEED_FOV_RATE = 2;
const G = 9.81;

/// The roll (rad, positive: to the right) for a bend of `curve` (1/m,
/// positive: turning right) at `speed` m/s.
export function bendLean(curve, speed) {
  return Math.max(-LEAN_MAX, Math.min(LEAN_MAX, ((curve * speed * speed) / G) * LEAN_SCALE));
}

/// The camera's roll with the player's own steering in it (`steering` -1 to 1)
/// at `speed` with a top speed of `top`.
export function rideLean(curve, speed, steering, top) {
  const lean = bendLean(curve, speed) + STEER_LEAN * steering * Math.min(1, speed / top);
  return Math.max(-LEAN_ALL, Math.min(LEAN_ALL, lean));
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

// ---- The broadcast (M30 E3): the race on airace.fun -------------------------

/// Three cameras over the leader (the rider followed), from above: how
/// far behind (m along the road), how high (m), how far sideways (m; the
/// tower swaps sides at each cut), how far ahead of the leader they look (m)
/// and their field of view (degrees). The fourth (M32 D) looks through the
/// leader's eyes: from the saddle over the horse's head, no zoom, no bob (the
/// horse hops, the view doesn't).
export const SHOTS = [
  { name: "Overhead", back: 16, up: 46, side: 0, ahead: 14, fov: 42 },
  { name: "Tower", back: 24, up: 26, side: 30, ahead: 2, fov: 36 },
  { name: "High chase", back: 26, up: 15, side: 0, ahead: 16, fov: 50 },
  { name: "Rider's eyes", eyes: true, back: -0.05, up: 2.7, side: 0, ahead: 14, fov: 62 },
];
/// While the leader is on foot there is nothing to ride: this one instead
/// (High chase), for EYES_BACK_S seconds at least.
const ON_FOOT = 2;
export const EYES_BACK_S = 2.5;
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
    this.sided = 0; // shots from the side so far (the tower's side alternates)
    this.shown = 0; // the camera on screen: `index`, or ON_FOOT in place of the eyes
    this.who = null; // whose eyes
    this.footUntil = -Infinity; // s: no eyes before then
  }

  /// The shot at time `t` (s) of `leader` ({ id, mounted }): { ...SHOTS[i],
  /// side, fov (zoomed), cut (it began this frame: jump there, don't drift) }.
  shot(t, leader = { id: 0, mounted: true }) {
    let cut = this.since === null;
    if (!cut && this.auto && t - this.since >= CUT_S) {
      this.index = (this.index + 1) % SHOTS.length;
      cut = true;
    }
    if (cut) {
      this.since = t;
      if (SHOTS[this.index].side) this.sided++;
    }
    if (!leader.mounted) this.footUntil = t + EYES_BACK_S;
    const shown = SHOTS[this.index].eyes && t < this.footUntil ? ON_FOOT : this.index;
    // Off the eyes, back to them, or to somebody else's: a clean cut.
    if (shown !== this.shown || (SHOTS[shown].eyes && leader.id !== this.who)) cut = true;
    this.shown = shown;
    this.who = leader.id;
    const s = SHOTS[shown];
    const zoom = s.eyes ? 1 : 1 + ZOOM * Math.sin(((t - this.since) / ZOOM_S) * 2 * Math.PI);
    const side = this.sided % 2 === 0 ? -s.side : s.side;
    return { ...s, side, fov: s.fov * zoom, cut };
  }

  /// The race watched jumps elsewhere: a cut there, on Auto to the next camera.
  jump() {
    if (this.auto && this.since !== null) this.index = (this.index + 1) % SHOTS.length;
    this.since = null;
  }

  /// A camera picked (0-3): held there; or Auto again (null).
  pick(index) {
    this.auto = index === null;
    if (index !== null && index !== this.index) {
      this.index = index;
      this.since = null;
    }
  }
}
