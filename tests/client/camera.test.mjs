// How the camera rides (M24 D): client/js/camera.js.
import { test } from "node:test";
import assert from "node:assert/strict";

const { LEAN_MAX, bendLean, ease, speedWiden } = await import(new URL("../../client/js/camera.js", import.meta.url));

test("the camera leans into a bend, more at speed, never past the most", () => {
  assert.equal(bendLean(0, 22), 0);
  assert.ok(bendLean(1 / 300, 22) > 0, "right bend: leans right");
  assert.ok(bendLean(-1 / 300, 22) < 0, "left bend: leans left");
  assert.ok(bendLean(1 / 300, 22) > bendLean(1 / 300, 11));
  assert.equal(bendLean(1 / 80, 30), LEAN_MAX);
  assert.equal(bendLean(-1 / 80, 30), -LEAN_MAX);
  assert.ok(bendLean(1 / 80, 22) > LEAN_MAX * 0.9, "the tightest bend at a gallop leans nearly all the way");
});

test("the view widens from half of top speed, fully at top speed", () => {
  assert.equal(speedWiden(0, 22), 0);
  assert.equal(speedWiden(11, 22), 0);
  assert.ok(speedWiden(16.5, 22) > 0.4 && speedWiden(16.5, 22) < 0.6);
  assert.equal(speedWiden(22, 22), 1);
  assert.equal(speedWiden(30, 22), 1, "boosts don't widen it more");
});

test("easing moves toward the target and never past it", () => {
  assert.equal(ease(0, 1, 5, 0), 0);
  const v = ease(0, 1, 5, 0.2);
  assert.ok(v > 0.6 && v < 0.65, `${v}`);
  assert.ok(ease(0, 1, 5, 10) <= 1);
});
