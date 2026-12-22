// Depth and detail in the land (M26 D): baked shading (chunks.js hollowLight,
// shadeFoot), gullies in the valley walls and the ground's patterns (track.js).
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { FLAT, SURFACES, TERRAIN_EDGE, Track } = await import(new URL("js/track.js", dir));
const { Chunks, hollowLight, shadeFoot } = await import(new URL("js/chunks.js", dir));
const { MeshBuilder, OBJECTS } = await import(new URL("js/scenery.js", dir));

const SEGS = 600;
/// A straight road of one region kind.
function worldOf(kind) {
  const road = {
    segs: SEGS,
    chunkLen: SEGS * 5,
    indexOf: (s) => Math.floor(s / (SEGS * 5)),
    chunk: (k) => ({
      start: k * SEGS * 5, curves: new Float32Array(SEGS), heights: new Float32Array(SEGS + 1),
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [],
      regions: [{ index: 0, start: k * SEGS * 5 - 200, length: SEGS * 5 + 400, kind }],
    }),
  };
  return { segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road };
}

test("hollows are darker, crests a little lighter, flat ground as it was", () => {
  assert.equal(hollowLight(0, 0, 0, -5, 0, 5, 0, 0), 1);
  assert.equal(hollowLight(0, 1, 2, -5, 0, 5, 1, 1), 1); // an even slope
  const hollow = hollowLight(3, 0, 3, -5, 0, 5, 0, 0);
  const crest = hollowLight(-3, 0, -3, -5, 0, 5, 0, 0);
  assert.ok(hollow < 0.8 && hollow >= 0.65, `${hollow}`);
  assert.ok(crest > 1 && crest <= 1.1, `${crest}`);
  assert.ok(hollowLight(100, 0, 100, -5, 0, 5, 100, 100) >= 0.65); // never darker than the most
});

test("objects are darker at their foot and under what overhangs", () => {
  const track = new Track(worldOf(0));
  track.focus(0);
  const b = new MeshBuilder();
  OBJECTS.tree(b, 0, 0, 0, 6, 0, track.paletteAt(100).lin, 1, 5);
  const before = b.col.slice(0, b.size);
  shadeFoot(b, 0, 0);
  let foot = 0;
  let top = 0;
  for (let k = 0; k < b.size; k += 3) {
    const ratio = b.col[k + 1] / before[k + 1];
    if (b.pos[k + 1] < 0.05) foot = Math.max(foot, ratio);
    if (b.pos[k + 1] > 5 && b.nor[k + 1] > 0) top = Math.max(top, ratio);
    assert.ok(ratio <= 1 + 1e-6);
  }
  assert.ok(foot > 0 && foot < 0.6, `foot ${foot}`);
  assert.ok(Math.abs(top - 1) < 1e-6, `top ${top}`);
});

test("valley walls have gullies and spurs; the field by the road stays flat", () => {
  const track = new Track(worldOf(2));
  track.focus(0);
  const wall = [];
  for (let s = 1000; s < 1400; s += 5) {
    assert.equal(track.groundAt(s, FLAT - 1), track.roadHeight(s));
    wall.push(track.groundAt(s, TERRAIN_EDGE - 10));
  }
  // Along the road the wall's height changes a fair bit from one 5 m step to the next somewhere.
  const steps = wall.slice(1).map((h, i) => Math.abs(h - wall[i]));
  assert.ok(Math.max(...steps) > 1, `${Math.max(...steps)}`);
});

test("every region's ground and road pattern adds up to all of it", () => {
  for (const { ground, road } of SURFACES) {
    assert.ok(Math.abs(ground.reduce((a, b) => a + b) - 1) < 1e-9);
    assert.ok(Math.abs(road.reduce((a, b) => a + b) - 1) < 1e-9);
  }
  const track = new Track(worldOf(1));
  track.focus(0);
  assert.deepEqual(track.surfaceAt(500, "ground"), SURFACES[1].ground);
});

test("the ground and the road carry their pattern to the shader", () => {
  const world = worldOf(5);
  const track = new Track(world);
  track.focus(0);
  const names = ["terrain", "road", "decal", "water", "scenery", "shadow", "billboard", "tufts"];
  const materials = { ...Object.fromEntries(names.map((n) => [n, new THREE.MeshBasicMaterial()])), life: {} };
  const chunks = new Chunks(track, world, materials, new THREE.Group());
  const { geos } = chunks.build(3);
  for (const name of ["terrain", "road"]) {
    const surface = geos[name].attributes.surface;
    assert.equal(surface.count, geos[name].attributes.position.count, name);
  }
  assert.deepEqual([...geos.road.attributes.surface.array.slice(0, 3)], SURFACES[5].road);
});
