import { test } from "node:test";
import assert from "node:assert/strict";

const { Pacer, drawEvery, drawEveryStill } = await import(new URL("../../client/js/pace.js", import.meta.url));

test("fast screens get every k-th refresh, never fewer than 60 a second", () => {
  assert.equal(drawEvery(60), 1);
  assert.equal(drawEvery(75), 1);
  assert.equal(drawEvery(90), 1);
  assert.equal(drawEvery(119.9), 2);
  assert.equal(drawEvery(120), 2);
  assert.equal(drawEvery(144), 2);
  assert.equal(drawEvery(165), 2);
  assert.equal(drawEvery(240), 4);
  assert.equal(drawEvery(30), 1);
});

/// Runs `pacer` for `seconds` on a screen of `hz` whose drawn pictures take
/// `work` ms; returns the pictures drawn in the last second.
function run(pacer, hz, seconds, work = 1, jitter = 0) {
  const gap = 1000 / hz;
  let now = 0;
  let busyUntil = 0;
  const drawn = [];
  for (let k = 0; now < seconds * 1000; k++) {
    now = k * gap + (k % 2 ? jitter : -jitter);
    if (now < busyUntil) continue; // still drawing: this refresh is missed
    if (pacer.refresh(now)) {
      drawn.push(now);
      busyUntil = now + work;
    }
  }
  return drawn.filter((t) => t >= (seconds - 1) * 1000).length;
}

test("a 120 Hz screen settles at 60 pictures a second", () => {
  const p = new Pacer();
  const fps = run(p, 120, 5, 1, 0.3);
  assert.equal(p.every, 2);
  assert.ok(Math.abs(fps - 60) <= 1, `${fps}`);
});

test("144 Hz draws 72, 90 Hz and 60 Hz draw every refresh", () => {
  assert.ok(Math.abs(run(new Pacer(), 144, 5) - 72) <= 1);
  assert.ok(Math.abs(run(new Pacer(), 90, 5) - 90) <= 1);
  assert.ok(Math.abs(run(new Pacer(), 60, 5) - 60) <= 1);
});

test("pictures that take longer than a refresh still give 60 on a 120 Hz screen", () => {
  // Every refresh after a picture is missed, so it reads as 60 Hz and draws
  // on each it sees; once pictures are quick again it finds the 120.
  const p = new Pacer();
  assert.ok(Math.abs(run(p, 120, 5, 11) - 60) <= 1);
  assert.ok(Math.abs(run(p, 120, 5, 1) - 60) <= 1);
  assert.equal(p.every, 2);
});

test("a screen too busy for 60 draws whatever it can", () => {
  const p = new Pacer();
  const fps = run(p, 120, 5, 20);
  assert.equal(p.every, 1);
  assert.ok(fps >= 39 && fps <= 41, `${fps}`);
});

test("a hidden tab's long gap is not a refresh", () => {
  const p = new Pacer();
  run(p, 120, 3);
  p.refresh(10_000);
  p.refresh(12_000);
  assert.equal(p.every, 2);
  assert.equal(Math.round(p.hz), 120);
});

test("readings that waver round the edge don't change the pace", () => {
  let every = 1;
  const seen = [];
  for (const hz of [175, 173.6, 174.9, 172.9, 176]) seen.push((every = drawEveryStill(hz, every)));
  assert.deepEqual(seen, [3, 3, 3, 3, 3]);
  // A real change of screen does, and every usual one is found at once.
  assert.equal(drawEveryStill(60, 3), 1);
  assert.equal(drawEveryStill(144, 3), 2);
  for (const hz of [60, 75, 90, 119.9, 144, 165, 175, 240]) assert.equal(drawEveryStill(hz, 1), drawEvery(hz), `${hz}`);
});
