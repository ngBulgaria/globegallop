// Automatic quality: the 3D view is drawn with fewer pixels (and, with the
// Graphics setting on Auto, at a lower graphics level: graphics.js `ladder`
// orders the steps) while frames are slow, and with more again once they
// have been smooth for a while.
// Fewer pixels only help when the graphics chip is the one holding things
// up, so a step down that doesn't make frames faster is taken back (a phone
// saving power that shows 30 a second whatever we do, say). Pure, so Node
// can test it (tests/client/).

const STEPS = [1, 0.8, 0.65, 0.5]; // of the full pixels per CSS pixel
const LOWEST = 0.75; // pixels per CSS pixel; below this it gets too blurry
const WINDOW = 2000; // ms of frames looked at for each decision
const WARM_UP = 3000; // ms after a ride starts that don't count
const SLOW = 48; // frames a second: fewer is slow (a 50 Hz screen is fine)
const SMOOTH = 57; // and from here on it is smooth
const GAIN = 1.08; // a step down has to make frames this much faster
const CALM = 20_000; // ms of smooth frames before trying a step up...
const CALM_MAX = 300_000; // ...doubled each time that went wrong, up to this
const HOLD = 60_000; // ms without another try after a step down was no use (doubled too)
const AWAY = 500; // ms: a longer frame is a tab in the background

/// The pixels per CSS pixel to choose from on a screen with at most `full`,
/// sharpest first.
export function ratiosFor(full) {
  const ratios = STEPS.map((f) => Math.max(f * full, Math.min(full, LOWEST)));
  return [...new Set(ratios)];
}

/// Frames a second, not counting the slowest few (a single hitch isn't
/// about pixels).
export function typicalFps(times) {
  const sorted = [...times].sort((a, b) => a - b);
  const kept = sorted.slice(0, Math.max(1, Math.floor(sorted.length * 0.95)));
  return (kept.length * 1000) / kept.reduce((sum, t) => sum + t, 0);
}

export class AutoQuality {
  constructor() {
    this.level = 0; // index into ratiosFor(...): 0 is the sharpest
    this.levels = STEPS.length;
    this.before = 0; // fps before the step just taken
    this.step = 0; // the step just taken: 1 down, -1 up, 0 none
    this.calm = 0; // ms of smooth frames so far
    this.calmNeeded = CALM;
    this.hold = 0; // ms left without trying a step down
    this.holdNext = HOLD;
    this.rideStarts();
  }

  /// How many levels there are (the screen decides).
  setLevels(n) {
    this.levels = n;
    this.level = Math.min(this.level, n - 1);
  }

  /// Starts over from the best step (the Graphics setting changed).
  restart() {
    this.level = 0;
    this.step = 0;
    this.calm = 0;
    this.calmNeeded = CALM;
    this.hold = 0;
    this.holdNext = HOLD;
    this.rideStarts();
  }

  /// The first seconds of a ride say nothing about the rest.
  rideStarts() {
    this.rest = WARM_UP;
    this.clear();
  }

  clear() {
    this.times = [];
    this.sum = 0;
  }

  /// A frame took `ms`; returns true when the level changed.
  frame(ms) {
    if (!(ms > 0)) return false;
    if (ms > AWAY) {
      this.clear();
      return false;
    }
    if (this.rest > 0) {
      this.rest -= ms;
      return false;
    }
    this.times.push(ms);
    this.sum += ms;
    if (this.sum < WINDOW) return false;
    const fps = typicalFps(this.times);
    const was = this.level;
    this.judge(fps, this.sum);
    this.clear();
    return this.level !== was;
  }

  judge(fps, ms) {
    const step = this.step;
    this.step = 0;
    this.hold = Math.max(0, this.hold - ms);
    this.calm = fps >= SMOOTH ? this.calm + ms : 0;
    if (fps < SLOW) {
      if (step === 1 && fps < this.before * GAIN) {
        // Fewer pixels were no use: back to the sharper picture.
        this.level--;
        this.hold = this.holdNext;
        this.holdNext *= 2;
      } else if (step === -1) {
        // More pixels were too many: wait longer before the next try.
        this.level++;
        this.calmNeeded = Math.min(CALM_MAX, this.calmNeeded * 2);
      } else if (this.level < this.levels - 1 && this.hold === 0) {
        this.level++;
        this.step = 1;
        this.before = fps;
      }
    } else if (this.level > 0 && this.calm >= this.calmNeeded) {
      this.level--;
      this.step = -1;
      this.calm = 0;
    }
  }
}
