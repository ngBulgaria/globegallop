import { test } from "node:test";
import assert from "node:assert/strict";

const { AutoQuality, ratiosFor, typicalFps } = await import(new URL("../../client/js/quality.js", import.meta.url));

/// Rides for `seconds` on a machine that manages `fpsAt(level)`; returns
/// the levels it went through.
function ride(q, seconds, fpsAt) {
  const levels = [q.level];
  for (let ms = 0; ms < seconds * 1000; ) {
    const took = 1000 / fpsAt(q.level);
    if (q.frame(took)) levels.push(q.level);
    ms += took;
  }
  return levels;
}

test("sharpness steps fit the screen and never get too blurry", () => {
  assert.deepEqual(ratiosFor(2), [2, 1.6, 1.3, 1]);
  assert.deepEqual(ratiosFor(1), [1, 0.8, 0.75]);
  assert.deepEqual(ratiosFor(0.5), [0.5]);
});

test("one hitch doesn't make a smooth ride slow", () => {
  const times = Array(110).fill(16.7);
  times.push(200);
  assert.ok(typicalFps(times) > 59);
});

test("a fast machine stays sharp", () => {
  assert.deepEqual(ride(new AutoQuality(), 120, () => 60), [0]);
});

test("a slow graphics chip gets fewer pixels until it is smooth", () => {
  const q = new AutoQuality();
  assert.deepEqual(ride(q, 15, (level) => [32, 42, 60, 60][level]), [0, 1, 2]);
});

test("where fewer pixels don't help, it goes back to sharp and rarely tries again", () => {
  const q = new AutoQuality();
  const levels = ride(q, 300, () => 30); // a phone saving power
  assert.equal(q.level, 0);
  assert.ok(levels.length <= 7, `${levels}`); // at 0, 1 and 3 minutes
});

test("once smooth for a while it tries sharper, less often when that fails", () => {
  const q = new AutoQuality();
  q.level = 1;
  assert.deepEqual(ride(q, 40, () => 60), [1, 0], "the machine is free again");
  const slow = new AutoQuality();
  const levels = ride(slow, 300, (level) => [40, 60][Math.min(level, 1)]);
  assert.ok(levels.length <= 9, `${levels}`);
});

test("a tab in the background says nothing about speed", () => {
  const q = new AutoQuality();
  q.frame(4000);
  for (let k = 0; k < 50; k++) q.frame(1000);
  assert.equal(q.level, 0);
});
