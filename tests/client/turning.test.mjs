// How a turning horse looks (M41 A): client/js/turning.js, the pose in
// models.js and the camera's roll in camera.js.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const js = (name) => import(new URL(`../../client/js/${name}`, import.meta.url));
const turning = await js("turning.js");
const { LEAN_MAX, leanFor, steeringOf, turnRate, yawFor } = turning;
const { LEAN_ALL, STEER_LEAN, bendLean, ease, rideLean } = await js("camera.js");
const { createHorse, lookFor, poseHorse } = await js("models.js");
const THREE = await import(new URL("../../client/vendor/three/three.module.js", import.meta.url));

const TOP = 25;
const FULL = 3 + 0.15 * TOP; // m/s sideways at a gallop
const TIGHT = 1 / 80;
const close = (a, b, msg, by = 1e-6) => assert.ok(Math.abs(a - b) < by, `${msg}: ${a}, not ${b}`);

test("it knows the game's steering", () => {
  const rules = readFileSync(new URL("../../shared/src/tuning.rs", import.meta.url), "utf8");
  for (const name of ["STEER_BASE", "STEER_PER_SPEED", "CURVE_DRIFT"]) {
    assert.equal(turning[name], Number(new RegExp(`const ${name}: f32 = ([\\d.]+);`).exec(rules)[1]), name);
  }
});

test("the horse leans into a bend it holds, as far as it goes in the tightest", () => {
  assert.equal(leanFor(0, TOP, 0), 0, "upright on a straight");
  assert.ok(leanFor(0, TOP, TIGHT) > LEAN_MAX * 0.95, "the tightest bend at a gallop");
  assert.ok(leanFor(0, TOP, -TIGHT) < -LEAN_MAX * 0.95, "to the left as well");
  assert.ok(leanFor(0, TOP, 1 / 300) < LEAN_MAX / 3, "a wide one: a little");
  assert.ok(leanFor(0, 8, TIGHT) < LEAN_MAX / 5, "slowly: hardly");
  const drift = turning.CURVE_DRIFT * TOP * TOP * TIGHT;
  assert.ok(leanFor(-drift, TOP, TIGHT) < leanFor(0, TOP, TIGHT) * 0.6, "carried out of it: less");
  assert.ok(leanFor(FULL, TOP, 0) > 0.12, "changing lanes");
  assert.equal(leanFor(FULL, TOP * 1.3, TIGHT), LEAN_MAX, "never more");
});

test("it points where it goes, so its feet don't slide", () => {
  assert.ok(yawFor(0, TOP) === 0);
  close(yawFor(FULL, TOP), -Math.atan(FULL / TOP), "to the right");
  close(yawFor(-FULL, TOP), Math.atan(FULL / TOP), "to the left");
  assert.ok(Math.abs(yawFor(4.2, 8)) > Math.abs(yawFor(FULL, TOP)), "tighter when slow");
});

test("how hard a rider steers shows, holding a bend too", () => {
  assert.equal(steeringOf(0, TOP, 0), 0);
  close(steeringOf(FULL, TOP, 0), 1, "full to the right");
  const drift = turning.CURVE_DRIFT * TOP * TOP * TIGHT;
  close(steeringOf(-drift, TOP, TIGHT), 0, "nobody steers: the bend carries it out");
  assert.ok(steeringOf(0, TOP, TIGHT) > 0.7 && steeringOf(0, TOP, TIGHT) < 0.8, "about 3/4 holds the tightest");
  assert.equal(steeringOf(-99, TOP, 0), -1);
});

test("neck and rider go all the way with a press, and stay in a bend between taps", () => {
  const { lookFor: look } = turning;
  assert.equal(look(0, TOP, 0), 0);
  assert.equal(look(1, TOP, 0), 1);
  assert.equal(look(-1, TOP, TIGHT), -1, "steering out of the bend");
  assert.ok(look(0, TOP, TIGHT) > 0.4 && look(0, TOP, TIGHT) < 0.6, "between taps");
  assert.ok(turnRate(0, 1) > 2 * turnRate(1, 0), "quick to turn, slower back");
  assert.equal(turnRate(1, -1), turnRate(0, 1), "quick to the other side too");
});

test("the camera rolls a little with your steering, never past 4°", () => {
  assert.equal(rideLean(TIGHT, TOP, 0, TOP), bendLean(TIGHT, TOP), "without it, as before");
  close(rideLean(0, TOP, 1, TOP), STEER_LEAN, "full steering on a straight");
  assert.ok(rideLean(0, 5, 1, TOP) < STEER_LEAN / 4, "slowly: hardly");
  assert.equal(rideLean(TIGHT, 33, 1, TOP), LEAN_ALL);
  assert.equal(rideLean(-TIGHT, 33, -1, TOP), -LEAN_ALL);
  assert.ok(LEAN_ALL < (4.1 * Math.PI) / 180);
});

/// The horse's head and the rider's, posed: where they are.
function heads(o) {
  const horse = createHorse(lookFor(1));
  poseHorse(horse, { phase: 0, gait: 3, speed: 20, time: 0, ...o });
  horse.updateMatrixWorld(true);
  const at = (bone, p) => {
    const { bones } = horse.userData;
    const inverse = horse.skeleton.boneInverses[bone];
    return new THREE.Vector3(...p).applyMatrix4(inverse).applyMatrix4(bones[bone].matrixWorld);
  };
  return { nose: at(2, [0, 2.1, -1.5]), face: at(13, [0, 2.49, 0]) };
}

test("the horse looks into the turn and the rider leans there, kicking or not", () => {
  const straight = heads({});
  assert.ok(Math.abs(straight.nose.x) < 1e-6 && Math.abs(straight.face.x) < 1e-6);
  const right = heads({ turn: 1 });
  const left = heads({ turn: -1 });
  assert.ok(right.nose.x > 0.1, `nose ${right.nose.x}`);
  assert.ok(right.face.x > 0.05, `face ${right.face.x}`);
  close(left.nose.x, -right.nose.x, "the same to the left", 1e-3);
  const kick = heads({ kick: 1, kickSide: 1 });
  const both = heads({ kick: 1, kickSide: 1, turn: 1 });
  assert.ok(both.face.x > kick.face.x + 0.05, "leaning into the turn while kicking");
});

test("a press shows in the first frame, the body follows, at any frame rate", () => {
  const after = (rate, seconds, fps) => {
    let v = 0;
    for (let k = 0; k < Math.round(seconds * fps); k++) v = ease(v, 1, rate, 1 / fps);
    return v;
  };
  assert.ok(after(turning.TURN_RATE, 1 / 60, 60) > 0.25, "neck and rider");
  close(after(turning.LEAN_RATE, 0.5, 30), after(turning.LEAN_RATE, 0.5, 120), "30 or 120 fps");
});

test("the body leans into a press as the game builds up the turn (M41 B)", () => {
  const rules = readFileSync(new URL("../../shared/src/tuning.rs", import.meta.url), "utf8");
  const gallop = Number(/const STEER_RESPONSE_GALLOP: f32 = ([\d.]+);/.exec(rules)[1]);
  let [vx, lean, yaw] = [0, 0, 0];
  const at = {};
  for (let frame = 1; frame <= 30; frame++) {
    if (frame % 3 === 1) vx += (FULL - vx) * gallop * 0.05; // a tick every third frame at 60 fps
    lean = ease(lean, leanFor(vx, TOP, 0), turning.LEAN_RATE, 1 / 60);
    yaw = ease(yaw, yawFor(vx, TOP), turning.YAW_RATE, 1 / 60);
    at[frame] = lean / leanFor(FULL, TOP, 0);
  }
  assert.ok(at[3] > 0.1 && at[3] < 0.5, `a start within the first tick: ${at[3]}`);
  assert.ok(at[15] > 0.7, `most of it in a quarter of a second: ${at[15]}`);
  assert.ok(at[30] > 0.97 && yaw / yawFor(FULL, TOP) > 0.97, "all of it in half a second");
});
