// Horses and riders up close (M26 E): rider looks, mane and tail hair on
// their own bones (models.js), hoof dust as 3D particles (dust.js).
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { PATTERNS, colorsOf, createHorse, lookFor, poseHorse } = await import(new URL("js/models.js", dir));
const { DUST_SLOTS, Dust } = await import(new URL("js/dust.js", dir));

test("riders tell apart: helmets, stripes and jacket patterns vary by id", () => {
  const looks = Array.from({ length: 40 }, (_, id) => lookFor(id));
  const kinds = new Set(looks.map((l) => `${l.shirt}${l.helmet}${l.stripe}${l.pattern}`));
  assert.ok(kinds.size >= 25, `${kinds.size} different riders in 40`);
  for (const p of PATTERNS.keys()) assert.ok(looks.some((l) => l.pattern === p), PATTERNS[p]);
  assert.equal(new Set(looks.map((l) => l.key)).size, new Set(looks.map((l) => JSON.stringify(l))).size);
});

test("you always look the same; bots stay plain grey", () => {
  const me = [lookFor(3, true), lookFor(8, true)];
  assert.equal(me[0].rider, me[1].rider);
  assert.equal(PATTERNS[me[0].pattern], "band");
  const bot = lookFor(5, false, true);
  assert.equal(PATTERNS[bot.pattern], "plain");
  assert.equal(bot.stripe, false);
  const c = colorsOf(bot);
  assert.equal(c.band, bot.shirt);
  assert.equal(c.helmetStripe, bot.helmet);
});

test("every colour a rider's shape names is a colour", () => {
  for (const look of [lookFor(1), lookFor(2), lookFor(4, true), lookFor(7, false, true)]) {
    const c = colorsOf(look);
    for (const name of ["helmet", "helmetStripe", "shoulders", "band", "sash", "sashTop", "shirt", "scarf"]) {
      assert.match(c[name], /^#[0-9a-f]{6}$/, `${name} of ${look.key}`);
    }
  }
});

test("the mane and the long tail hair move on their own bones", () => {
  const horse = createHorse(lookFor(1));
  const bones = horse.userData.bones;
  const [hair, mane] = [bones[17], bones[18]];
  poseHorse(horse, { phase: 1, gait: 0, speed: 3, time: 2 });
  const walk = [hair.rotation.x, mane.quaternion.clone()];
  poseHorse(horse, { phase: 1, gait: 3, speed: 20, time: 2 });
  assert.notEqual(hair.rotation.x, walk[0]);
  assert.ok(mane.quaternion.angleTo(walk[1]) > 0.05);
  assert.ok(mane.quaternion.angleTo(new THREE.Quaternion()) > 0.1);
});

test("dust stays where it was kicked up while the camera moves far on", () => {
  const dust = new Dust(new THREE.Scene());
  const origin = { x: 5000, z: -300 };
  dust.add(origin, 1, 0.2, 2, 0, 1, 0, 0.6, 1, [1, 1, 1]);
  dust.update(origin, 0.1, 500);
  assert.equal(dust.live(), 1);
  const world = () => [dust.at.array[0] + dust.anchor.x, dust.at.array[2] + dust.anchor.z];
  assert.deepEqual(world(), [5001, -298]);
  dust.update({ x: 6500, z: -300 }, 0.1, 500); // far enough for the anchor to move
  assert.equal(dust.anchor.x, 6500);
  assert.deepEqual(world(), [5001, -298]);
  dust.update(origin, 1, 500);
  assert.equal(dust.live(), 0);
  for (let k = 0; k < DUST_SLOTS + 5; k++) dust.add(origin, 0, 0, 0, 0, 0, 0, 1, 1, [1, 1, 1]);
  assert.equal(dust.live(), DUST_SLOTS);
});
