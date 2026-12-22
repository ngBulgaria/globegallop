// Weather and effects in the 3D world (M39 D): client/js/downfall.js,
// effects.js and what dust.js does for them.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const js = (name) => import(new URL(`../../client/${name}`, import.meta.url));
const THREE = await js("vendor/three/three.module.js");
const { Downfall, FALLS, wrapped } = await js("js/downfall.js");
const { Auras, burst, explode, trail } = await js("js/effects.js");
const { DUST_SLOTS, Dust } = await js("js/dust.js");
const { HIGH, LOOKS, LOW, MEDIUM } = await js("js/graphics.js");

const NOTHING = { rain: 0, snow: 0, leaves: 0 };
const close = (a, b, msg, by = 1e-4) => assert.ok(Math.abs(a - b) < by, `${msg}: ${a}, not ${b}`);

/// A Downfall with a camera 5 m up in a world whose origin moves with it.
function falling() {
  const camera = new THREE.PerspectiveCamera(60, 2, 0.1, 3000);
  camera.position.y = 5;
  camera.updateMatrixWorld();
  const origin = { x: 123456.5, z: -98765.25 };
  const down = new Downfall(new THREE.Scene());
  return { camera, origin, down,
    kind: (name) => down.kinds.find((k) => k.name === name),
    step: (amounts, dt, share = 1) => down.update(amounts, camera, origin, dt, share, 1, [800, 400], 350) };
}

/// Where flake `seed` is in the world, as the shader works it out (without its swing).
function place({ mesh, fall }, origin, seed) {
  const u = mesh.material.uniforms;
  return ["x", "y", "z"].map((axis, k) => wrapped(seed[k] * fall.box[k] + u.moved.value[axis], fall.box[k])
    - fall.box[k] / 2 + u.middle.value[axis] + (origin[axis] ?? 0));
}

test("wrapped stays within the box, below zero too", () => {
  assert.equal(wrapped(7, 5), 2);
  assert.equal(wrapped(-1, 5), 4);
  assert.equal(wrapped(-10, 5), 0);
});

test("less falls and burns on lower levels, never nothing", () => {
  assert.ok(LOOKS[LOW].fall > 0 && LOOKS[LOW].fall < LOOKS[MEDIUM].fall && LOOKS[MEDIUM].fall < LOOKS[HIGH].fall);
  assert.equal(LOOKS[HIGH].fall, 1);
  assert.ok(LOOKS[LOW].dust > 0 && LOOKS[LOW].dust < LOOKS[MEDIUM].dust);
});

test("only what falls here is drawn, as much as the weather and the level say", () => {
  const { down, kind, step } = falling();
  step(NOTHING, 1 / 60);
  assert.ok(down.kinds.every((k) => !k.mesh.visible));
  step({ ...NOTHING, rain: 0.5 }, 1 / 60, 0.5);
  assert.ok(kind("rain").mesh.visible && !kind("snow").mesh.visible && !kind("leaves").mesh.visible);
  assert.equal(kind("rain").mesh.geometry.instanceCount, FALLS.rain.most / 4);
});

test("a flake stays where it is in the world as the camera rides on; it only falls and drifts", () => {
  const { origin, kind, step } = falling();
  const snow = { ...NOTHING, snow: 1 };
  const seed = [0.31, 0.62, 0.47];
  step(snow, 1 / 60);
  const before = place(kind("snow"), origin, seed);
  origin.z -= 0.5; // 30 m/s for a 60th
  origin.x += 0.1;
  step(snow, 1 / 60);
  const after = place(kind("snow"), origin, seed);
  const { box, down } = FALLS.snow;
  // The same place, or that place in the box next to it.
  const moved = after.map((v, k) => wrapped(v - before[k] + box[k] / 2, box[k]) - box[k] / 2);
  close(moved[1], -down / 60, "fell");
  assert.ok(Math.hypot(moved[0], moved[2]) < 0.03, `drifted ${moved[0]}, ${moved[2]}`);
});

test("rain comes at you: its streaks lean the way you ride, and not after a jump", () => {
  const { origin, kind, step } = falling();
  const rain = { ...NOTHING, rain: 1 };
  const streak = () => kind("rain").mesh.material.uniforms.streak.value;
  step(rain, 1 / 60);
  assert.ok(streak().y < 0 && Math.abs(streak().z) < 0.05, "straight down when standing");
  for (let k = 0; k < 90; k++) {
    origin.z -= 25 / 60;
    step(rain, 1 / 60);
  }
  // Riding toward -z at 25 m/s, a drop comes toward +z that fast (and a little wind).
  close(streak().z / FALLS.rain.shutter, 25 + FALLS.rain.wind * 0.6, "toward the rider", 0.1);
  const was = streak().z;
  origin.z -= 5000;
  step(rain, 1 / 60);
  close(streak().z, was, "a jump is no speed");
});

test("an explosion is over in two seconds, and has less in it on Low", () => {
  const count = (share) => {
    const dust = new Dust(new THREE.Scene());
    explode(dust, { x: 0, z: 0 }, { x: 0, y: 1.6, z: -10 }, share);
    const n = dust.live();
    dust.update({ x: 0, z: 0 }, 2, 500);
    assert.equal(dust.live(), 0);
    return n;
  };
  assert.ok(count(0.5) < count(1));
  assert.ok(count(1) * 5 < DUST_SLOTS, "five at once fit");
});

test("puffs keep the colour, drift and growth they were given; another world has none", () => {
  const dust = new Dust(new THREE.Scene());
  const origin = { x: 0, z: 0 };
  dust.add(origin, 0, 0, 0, 0, 0, 0, 1, 5, [1, 0.5, 0.25]);
  dust.add(origin, 0, 0, 0, 0, 0, 0, 1, 5, [1, 1, 1], { end: [0, 0, 0], opacity: 1, rise: -2, grow: 3 });
  assert.deepEqual([...dust.end.array.slice(0, 6)], [1, 0.5, 0.25, 0, 0, 0]);
  assert.deepEqual([...dust.style.array.slice(3, 6)], [1, -2, 3]);
  trail(dust, origin, { x: 0, y: 1.6, z: 0 });
  burst(dust, origin, { x: 0, y: 0, z: 0 }, 1.6, 0.7, [1, 1, 1], { n: 5 });
  assert.equal(dust.live(), 8);
  dust.clear();
  assert.equal(dust.live(), 0);
});

test("bubbles and bolts are used again every frame, and hidden when nobody has one", () => {
  const scene = new THREE.Scene();
  const auras = new Auras(scene);
  auras.warmUp();
  const shown = () => scene.children.filter((m) => m.visible).length;
  assert.equal(scene.children.length, 2);
  assert.equal(shown(), 0);
  for (let k = 0; k < 3; k++) {
    auras.begin(k);
    auras.shield();
    auras.shield();
    auras.sparks(4);
    auras.end();
    assert.equal(shown(), 3);
  }
  assert.equal(scene.children.length, 3);
  auras.begin(4);
  auras.end();
  assert.equal(shown(), 0);
});
