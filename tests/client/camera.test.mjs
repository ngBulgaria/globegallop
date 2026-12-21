// How the camera rides (M24 D): client/js/camera.js.
import { test } from "node:test";
import assert from "node:assert/strict";

const { CUT_S, Director, LEAN_MAX, SHOTS, ZOOM, bendLean, ease, speedWiden } = await import(new URL("../../client/js/camera.js", import.meta.url));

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

test("the broadcast cuts from camera to camera on Auto, each one from above", () => {
  const d = new Director();
  const first = d.shot(0);
  assert.ok(first.cut, "the first shot is a cut");
  assert.equal(first.name, SHOTS[0].name);
  assert.ok(!d.shot(CUT_S - 0.1).cut, "held until the cut");
  const next = d.shot(CUT_S);
  assert.ok(next.cut);
  assert.equal(next.name, SHOTS[1].name);
  assert.equal(d.shot(CUT_S * 2).name, SHOTS[2].name);
  assert.equal(d.shot(CUT_S * 3).name, SHOTS[0].name, "round again");
  for (const s of SHOTS) assert.ok(s.up >= 15, `${s.name} is up high`);
});

test("each camera zooms slowly in and out, never further than ZOOM", () => {
  const d = new Director();
  d.pick(2);
  const fovs = [];
  for (let t = 0; t < 30; t += 0.5) fovs.push(d.shot(t).fov);
  const base = SHOTS[2].fov;
  assert.ok(Math.min(...fovs) < base * (1 - ZOOM / 2), "it zooms in");
  assert.ok(Math.max(...fovs) > base * (1 + ZOOM / 2), "and out");
  assert.ok(fovs.every((f) => f >= base * (1 - ZOOM) - 1e-9 && f <= base * (1 + ZOOM) + 1e-9));
  for (let i = 1; i < fovs.length; i++) assert.ok(Math.abs(fovs[i] - fovs[i - 1]) < 2, "slowly");
});

test("a camera picked by hand is held; Auto cuts again", () => {
  const d = new Director();
  d.shot(0);
  d.pick(1);
  const picked = d.shot(1);
  assert.ok(picked.cut, "picking cuts to it at once");
  assert.equal(picked.name, SHOTS[1].name);
  assert.equal(d.shot(1 + CUT_S * 5).name, SHOTS[1].name, "held");
  d.pick(null);
  assert.equal(d.shot(1 + CUT_S * 6).name, SHOTS[2].name, "Auto moves on");
});

test("the tower watches from one side, then the other", () => {
  const d = new Director();
  const sides = [];
  for (let k = 0; k < 6; k++) {
    const s = d.shot(k * CUT_S);
    if (s.name === "Tower") sides.push(Math.sign(s.side));
  }
  assert.equal(sides.length, 2);
  assert.notEqual(sides[0], sides[1]);
});
