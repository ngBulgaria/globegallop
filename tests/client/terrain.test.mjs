import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { Track, TERRAIN_EDGE } = await import(new URL("js/track.js", dir));
const { Chunks, CHUNK_SEGS } = await import(new URL("js/chunks.js", dir));

const SEGS = 600;

/// A road of 3 km stretches that all have the same curves, nothing on it.
function worldWith(curves) {
  const road = {
    segs: SEGS,
    chunkLen: SEGS * 5,
    indexOf: (s) => Math.floor(s / (SEGS * 5)),
    chunk: (k) => ({
      start: k * SEGS * 5, curves, heights: new Float32Array(SEGS + 1),
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [],
      regions: [{ index: 0, start: k * SEGS * 5 - 200, length: SEGS * 5 + 400, kind: 0 }],
    }),
  };
  return { segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road };
}

/// A straight, then an S of the tightest bends there are (80 m), eased in.
function tightCurves() {
  const curves = new Float32Array(SEGS);
  for (let i = 0; i < 40; i++) {
    const bend = Math.min(1, i / 8, (39 - i) / 8) / 80;
    curves[20 + i] = bend;
    curves[60 + i] = -bend;
  }
  return curves;
}

function build(world) {
  const track = new Track(world);
  const names = ["terrain", "road", "decal", "water", "scenery", "shadow", "billboard", "tufts"];
  const materials = { ...Object.fromEntries(names.map((n) => [n, new THREE.MeshBasicMaterial()])), life: {} };
  return { track, chunks: new Chunks(track, world, materials, new THREE.Group()) };
}

test("the hillside doesn't fold over itself inside tight bends", () => {
  const { track, chunks } = build(worldWith(tightCurves()));
  track.focus(0);
  for (let c = 0; c < 6; c++) {
    const { position: P } = chunks.build(c).geos.terrain.attributes;
    const index = chunks.chunks.get(c).geos.terrain.index;
    const wide = P.count / (CHUNK_SEGS + 1);
    for (let k = 0; k < index.count; k += 3) {
      const [a, b, d] = [0, 1, 2].map((j) => index.getX(k + j));
      if (a % wide === 0 || a % wide === wide - 2) continue; // the skirts hang straight down
      const up = (P.getZ(b) - P.getZ(a)) * (P.getX(d) - P.getX(a)) - (P.getX(b) - P.getX(a)) * (P.getZ(d) - P.getZ(a));
      assert.ok(up > 0, `chunk ${c}: triangle ${k / 3} faces down`);
    }
  }
});

test("only far out, inside bends, is the ground drawn together", () => {
  const { track } = build(worldWith(tightCurves()));
  track.focus(0);
  const bend = track.locate(40 * 5); // the middle of the right-hand bend
  for (const x of [-130, -60, -15, 0, 15, 30]) assert.equal(track.squeeze(bend, x), x);
  let last = 30;
  for (const x of [40, 60, 90, TERRAIN_EDGE]) {
    const at = track.squeeze(bend, x);
    assert.ok(at > last && at < 80, `${x} m lies at ${at} m`);
    last = at;
  }
  assert.equal(track.squeeze(track.locate(10), TERRAIN_EDGE), TERRAIN_EDGE); // on a straight
});

test("the world tells how far ahead it is built, until all of it is", () => {
  for (const covered of [false, true]) {
    const { track, chunks } = build(worldWith(tightCurves()));
    track.focus(300);
    const built = [];
    do built.push(chunks.update(300, 40, 1000, { x: 0, z: 0 }, covered));
    while (built.at(-1) !== Infinity && built.length < 500);
    // In view, what is near is there at once; covered, it may come bit by bit.
    if (!covered) assert.ok(built[0] > 160 && built[0] < 1000, `at first up to ${built[0]} m`);
    assert.equal(built.at(-1), Infinity);
    assert.deepEqual(built, built.toSorted((a, b) => a - b));
    for (let c = 2; c <= 13; c++) assert.ok(chunks.chunks.get(c).group.visible, `chunk ${c}`);
  }
});

test("after a jump, covered, the chunk under the camera comes first and the rest nearest first", () => {
  const { track, chunks } = build(worldWith(tightCurves()));
  track.focus(300);
  assert.equal(chunks.missing(300), true);
  const order = [];
  for (let frame = 0; frame < 500 && order.length < 14; frame++) {
    chunks.update(300, 40, 1000, { x: 0, z: 0 }, true);
    for (const c of chunks.chunks.keys()) if (!order.includes(c)) order.push(c);
  }
  assert.equal(chunks.missing(300), false);
  const span = chunks.span;
  const here = Math.floor(300 / span);
  assert.equal(order[0], here);
  // Ahead, nearer before farther.
  const ahead = order.filter((c) => c > here);
  assert.deepEqual(ahead, ahead.toSorted((a, b) => a - b));
});

test("far chunks are built bit by bit and come out the same", () => {
  const world = worldWith(tightCurves());
  const whole = build(world);
  const bits = build(world);
  whole.track.focus(0);
  bits.track.focus(0);
  whole.chunks.build(3);
  let frames = 1;
  for (; !bits.chunks.chunks.has(3); frames++) bits.chunks.work(3, 0);
  assert.ok(frames > CHUNK_SEGS, `took ${frames} frames`);
  const [a, b] = [whole, bits].map(({ chunks }) => chunks.chunks.get(3).geos);
  assert.deepEqual(Object.keys(a), Object.keys(b));
  for (const name of Object.keys(a)) {
    assert.deepEqual(a[name].attributes.position.array, b[name].attributes.position.array, name);
  }
});
