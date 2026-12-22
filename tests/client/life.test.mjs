// Horses and the land up close (M39 E): joints that bend and baked shade
// (models.js), hoof prints (prints.js), and what moves by itself: sails,
// flags, smoke, birds (life.js).
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const js = (name) => import(new URL(`../../client/${name}`, import.meta.url));
const THREE = await js("vendor/three/three.module.js");
const { Parts, createHorse, hoofAt, landings, lookFor, paint, poseHorse } = await js("js/models.js");
const { IN_SAND, IN_SNOW, PRINT_LIFE, PRINT_SLOTS, Prints } = await js("js/prints.js");
const { Birds, dropLife, flockAt, lifeMaterials, lifeMeshes, lifeShapes } = await js("js/life.js");
const { MeshBuilder, OBJECTS } = await js("js/scenery.js");
const { Track } = await js("js/track.js");
const { WIND_WAY } = await js("js/nature.js");
const { Sky } = await js("js/sky.js");
const { HIGH, LOOKS, LOW, MEDIUM } = await js("js/graphics.js");

test("Low leaves out hoof prints, smoke and birds", () => {
  assert.deepEqual([LOW, MEDIUM, HIGH].map((l) => LOOKS[l].prints), [false, true, true]);
  assert.deepEqual([LOW, MEDIUM, HIGH].map((l) => LOOKS[l].life), [false, true, true]);
});

test("a bent knee stays whole: the leg's two halves meet at every point", () => {
  const horse = createHorse(lookFor(1));
  const { position, skinWeight } = horse.geometry.attributes;
  // The ends of both halves lie at the knee's height, in the same places.
  const ends = new Map();
  for (let i = 0; i < position.count; i++) {
    if (Math.abs(position.getY(i) - 0.57) > 1e-4 || skinWeight.getY(i) === 0) continue;
    const key = [position.getX(i), position.getZ(i)].map((v) => v.toFixed(4)).join(" ");
    ends.set(key, [...(ends.get(key) ?? []), i]);
  }
  const shared = [...ends.values()].filter((list) => list.length > 1);
  assert.ok(shared.length >= 4 * 10, `${shared.length} points shared`);
  poseHorse(horse, { phase: 1.2, gait: 3, speed: 20, time: 1 });
  horse.updateMatrixWorld(true);
  const at = (i) => horse.applyBoneTransform(i, new THREE.Vector3().fromBufferAttribute(position, i));
  for (const [first, ...rest] of shared) for (const i of rest) assert.ok(at(first).distanceTo(at(i)) < 1e-4);
});

test("a tube's sides face outward, whatever way it goes", () => {
  const p = new Parts();
  p.tube([[0, 0, 0, 0.3], [0, 0.5, -0.4, 0.2], [0, 1, -0.8, 0.1]], 0, "#ffffff", "#ffffff");
  p.tube([[2, 1, 0, 0.3], [2, 0, 0, 0.2]], 0, "#ffffff", "#ffffff");
  const { index, attributes } = p.shape().geo;
  const v = (a, k) => new THREE.Vector3().fromBufferAttribute(attributes[a], index.getX(k));
  for (let k = 0; k < index.count; k += 3) {
    const face = v("position", k + 1).sub(v("position", k)).cross(v("position", k + 2).sub(v("position", k)));
    if (face.length() > 1e-6) assert.ok(face.dot(v("normal", k)) > 0, `face ${k / 3}`);
  }
});

test("parts shade one another where they face each other, not elsewhere", () => {
  const p = new Parts();
  p.ellipsoid([0, 0, 0], [0.4, 0.4, 0.4], 0, "#ffffff");
  p.ellipsoid([0, 0.9, 0], [0.4, 0.4, 0.4], 0, "#ffffff");
  const { position, color } = paint(p.shape()).attributes;
  const half = position.count / 2;
  let [top, bottom] = [0, 0];
  for (let i = 0; i < half; i++) {
    if (position.getY(i) > position.getY(top)) top = i;
    if (position.getY(i) < position.getY(bottom)) bottom = i;
  }
  assert.ok(color.getX(top) < 0.8, `${color.getX(top)}`);
  assert.equal(color.getX(bottom), 1);
});

test("every leg comes down once a stride, ahead of where it stands", () => {
  for (const gait of [0, 1, 2, 3]) {
    let legs = [];
    for (let k = 0; k < 200; k++) legs = legs.concat(landings(gait, 5 + (k / 200) * Math.PI * 2, 5 + ((k + 1) / 200) * Math.PI * 2));
    assert.deepEqual(legs.toSorted(), [0, 1, 2, 3], `gait ${gait}`);
    assert.deepEqual(landings(gait, 3, 3), []);
  }
  assert.ok(hoofAt(3, 0)[0] > hoofAt(0, 0)[0], "farther at a gallop");
  assert.ok(hoofAt(3, 0)[1] < 0 && hoofAt(3, 1)[1] > 0, "left and right");
  assert.ok(hoofAt(3, 0)[0] > hoofAt(3, 2)[0], "front legs before hind legs");
});

test("prints stay where they were pressed, and the oldest make room", () => {
  const prints = new Prints(new THREE.Scene());
  const origin = { x: 9000, z: 50 };
  prints.update(origin, 1);
  prints.add(origin, 1, 0, 2, [0, 0, -1], IN_SNOW);
  const world = () => [prints.at.array[0] + prints.anchor.x, prints.at.array[2] + prints.anchor.z];
  assert.deepEqual(world(), [9001, 52]);
  prints.update({ x: 11500, z: 50 }, 1);
  assert.equal(prints.anchor.x, 11500);
  assert.deepEqual(world(), [9001, 52]);
  assert.equal(prints.at.array[3], 1);
  assert.ok(prints.mesh.visible);
  for (let k = 0; k < PRINT_SLOTS; k++) prints.add(origin, 5, 0, 5, [0, 0, -1], IN_SAND);
  assert.equal(prints.way.array[3], IN_SAND);
  prints.update(origin, PRINT_LIFE + 0.1);
  assert.ok(!prints.mesh.visible, "nothing is drawn once all are gone");
  prints.clear();
  assert.ok(prints.at.array.every((v, k) => k % 4 !== 3 || v < -PRINT_LIFE));
});

/// What OBJECTS[kind] notes for hashes 0-4095 (every 37th).
function notesOf(kind, size) {
  const track = new Track({ segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road: {
    segs: 600, chunkLen: 3000, indexOf: () => 0, chunk: () => ({ start: 0, curves: new Float32Array(600), heights: new Float32Array(601),
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [], regions: [{ index: 0, start: -200, length: 3400, kind: 6 }] }) } });
  track.focus(0);
  const pal = track.paletteAt(1500).lin;
  const b = new MeshBuilder();
  for (let h = 0; h < 4096; h += 37) OBJECTS[kind](b, 0, 0, 0, size, 0.4, pal, h, 14);
  return b.notes;
}

test("windmills note their sails, towers fly flags, some chimneys smoke", () => {
  const all = 111;
  assert.deepEqual([...new Set(notesOf("windmill", 12).map((n) => n.kind))], ["sails"]);
  assert.equal(notesOf("windmill", 12).length, all);
  assert.equal(notesOf("belltower", 24).filter((n) => n.kind === "flags").length, all);
  for (const [kind, size] of [["cottage", 6], ["townhouse", 11], ["tent", 5]]) {
    const smoke = notesOf(kind, size).filter((n) => n.kind === "smoke");
    assert.ok(smoke.length > all * 0.1 && smoke.length < all * 0.7, `${kind}: ${smoke.length} of ${all}`);
  }
  for (const n of notesOf("gate", 1)) {
    assert.equal(n.kind, "flags");
    const way = [Math.cos(n.yaw), -Math.sin(n.yaw)]; // where +x of the flag points
    way.forEach((v, k) => assert.ok(Math.abs(v - WIND_WAY[k]) < 1e-9, "flags fly with the wind"));
  }
});

test("a chunk's notes become one mesh a kind, thrown away without the shared shapes", () => {
  const shapes = lifeShapes();
  const at = { x: 1, y: 2, z: 3, yaw: 0, size: 2, color: [1, 0, 0] };
  const life = lifeMeshes(shapes, lifeMaterials(), [{ kind: "sails", ...at }, { kind: "flags", ...at }, { kind: "flags", ...at }, { kind: "smoke", ...at }]);
  assert.deepEqual(Object.keys(life), ["sails", "flags", "smoke"]);
  assert.equal(life.flags.count, 2);
  assert.ok(life.smoke.geometry.attributes.position.count > 1);
  let dropped = 0;
  shapes.sails.addEventListener("dispose", () => dropped++);
  life.smoke.geometry.addEventListener("dispose", () => (dropped += 10));
  dropLife(life);
  assert.equal(dropped, 10);
  assert.deepEqual(lifeMeshes(shapes, lifeMaterials(), []), {});
});

test("flocks lie ahead, one after another; none where no birds are, none on Low", () => {
  const scene = new THREE.Scene();
  const birds = new Birds(scene, lifeMaterials().birds);
  const seen = [];
  const place = (s) => (seen.push(s), { x: 0, y: 30, z: -s });
  for (let camU = -3000; camU < 9000; camU += 130) {
    seen.length = 0;
    birds.update(camU, true, place, () => 0);
    assert.equal(seen.length, 2);
    assert.ok(seen[0] >= camU - 60 && seen[1] > seen[0] && seen[1] < camU + 2200, `${camU}: ${seen}`);
  }
  assert.ok(birds.flocks.every((f) => f.visible));
  birds.update(0, true, place, () => 4); // the tech city
  assert.ok(birds.flocks.every((f) => !f.visible));
  birds.update(0, false, place, () => 0);
  assert.ok(birds.flocks.every((f) => !f.visible));
  assert.ok(flockAt(3).s < flockAt(4).s);
  // The clocks are the wind's own, not copies.
  const material = lifeMaterials().birds;
  assert.equal(new Birds(scene, material).flocks[0].material.uniforms.windTime, material.uniforms.windTime);
});

test("a mountain's light runs smoothly over it, brighter toward the sun", () => {
  const canvas = globalThis.document;
  const ctx = new Proxy({}, { get: () => () => ({ addColorStop() {} }), set: () => true });
  globalThis.document = { createElement: () => ({ getContext: () => ctx }) };
  try {
    const { mesh } = Sky.prototype.ridge.call(Object.create(Sky.prototype), 1000, 60, 200, 1, 300);
    const { position, color } = mesh.geometry.attributes;
    const at = new Map();
    let [least, most] = [9, 0];
    for (let i = 0; i < position.count; i++) {
      const key = [position.getX(i), position.getY(i), position.getZ(i)].map((v) => v.toFixed(2)).join(" ");
      const light = color.getX(i);
      if (at.has(key)) assert.ok(Math.abs(at.get(key) - light) < 1e-6, "one light a point, not one a triangle");
      at.set(key, light);
      [least, most] = [Math.min(least, light), Math.max(most, light)];
    }
    assert.ok(most > least * 1.3, `${least} to ${most}`);
  } finally {
    globalThis.document = canvas;
  }
});
