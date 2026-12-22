// The frame cap (M25 A): fast screens (120 Hz, 144 Hz) don't need a picture
// on every refresh, and a phone drawing 120 a second heats up and slows
// down. We draw on every k-th refresh, k = drawEvery(refresh rate): 120 Hz
// -> 60 frames a second, 144 -> 72, 90 and 60 -> every refresh. (A plain
// "at most 60" would make a 90 Hz screen alternate and settle at 45, which
// automatic quality would read as slow.) The game ticks don't change.
//
// The refresh rate is read from the time between screen refreshes: the
// quick end of it (REFRESH_PART), as frames that are drawn may take longer
// than one refresh and skipped ones don't. Measured all the time, a second
// at a time, so a tab coming back or a long frame just counts as a gap.
// Pure, so Node can test it (tests/client/).

const MEASURE = 1000; // ms of refreshes for each reading
const REFRESH_PART = 0.2; // the gap this far up the sorted gaps is one refresh
const LONG_GAP = 100; // ms: a longer gap is a hitch or a hidden tab, not a refresh
const TOLERANCE = 0.1; // a 119.9 Hz reading is still a 120 Hz screen
const UNSURE = 0.02; // a reading this close (share) to another k doesn't change it

/// On every how many refreshes a screen of `hz` gets a picture (1: all).
export function drawEvery(hz) {
  return Math.max(1, Math.floor(hz / 60 + TOLERANCE));
}

/// The same for a new reading of `hz` while every `was`-th gets one: a
/// 175 Hz screen reads just over or under where 3 becomes 2, and would jump
/// between 58 and 87 pictures a second (M33 D).
export function drawEveryStill(hz, was) {
  const near = [hz * (1 - UNSURE), hz * (1 + UNSURE)].some((h) => drawEvery(h) === was);
  return near ? was : drawEvery(hz);
}

export class Pacer {
  constructor() {
    this.hz = 60; // refreshes a second, as last measured
    this.every = 1;
    this.gaps = [];
    this.sum = 0;
    this.last = null; // when the last refresh came (ms)
    this.drawn = -Infinity; // when the last picture was drawn (ms)
  }

  /// A screen refresh at `now` (ms, requestAnimationFrame's time); returns
  /// whether to draw a picture on it.
  refresh(now) {
    if (this.last !== null) this.note(now - this.last);
    this.last = now;
    // Half a refresh early counts: refreshes aren't exactly on time, and a
    // picture that came late doesn't move the next one.
    if (this.every > 1 && now - this.drawn < (this.every - 0.5) * (1000 / this.hz)) return false;
    this.drawn = now;
    return true;
  }

  note(gap) {
    if (!(gap > 0) || gap > LONG_GAP) return;
    this.gaps.push(gap);
    this.sum += gap;
    if (this.sum < MEASURE) return;
    this.gaps.sort((a, b) => a - b);
    this.hz = 1000 / this.gaps[Math.floor(this.gaps.length * REFRESH_PART)];
    this.every = drawEveryStill(this.hz, this.every);
    this.gaps = [];
    this.sum = 0;
  }
}
