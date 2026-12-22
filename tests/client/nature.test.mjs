// Life in the scenery (M24 B): client/js/nature.js, the sway in scenery.js,
// the tufts and dry grass in chunks.js.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { PALETTES, Track } = await import(new URL("js/track.js", dir));
const { MeshBuilder, OBJECTS } = await import(new URL("js/scenery.js", dir));
const { Chunks } = await import(new URL("js/chunks.js", dir));
const { MAX_TUFTS, REGION_TUFTS, tuftCount, tuftGeometry } = await import(new URL("js/nature.js", dir));

test("every region kind has its tufts and a dry grass colour", () => {
  assert.equal(REGION_TUFTS.length, PALETTES.length);
  for (const p of PALETTES) assert.equal(p.grassDry.length, 3);
});

test("a fraction of a tuft is one more tuft by chance", () => {
  assert.equal(tuftCount(6, 0.99), 6);
  assert.equal(tuftCount(1.2, 0.1), 2);
  assert.equal(tuftCount(1.2, 0.3), 1);
  assert.equal(tuftCount(0, 0), 0);
});

test("a tuft's blades sway at the tip, not the foot; its heads are marked; it is lit as the ground", () => {
  const g = tuftGeometry();
  const { position: P, sway, head, normal } = g.attributes;
  for (let k = 0; k < P.count; k++) {
    if (P.getY(k) === 0) assert.equal(sway.getX(k), 0);
    if (head.getX(k) === 1) assert.equal(sway.getX(k), 1);
    assert.deepEqual([normal.getX(k), normal.getY(k), normal.getZ(k)], [0, 1, 0]);
  }
  assert.ok([...head.array].some((h) => h === 1));
});

test("plants sway more the higher up; what doesn't bend stands still", () => {
  const pal = Object.fromEntries(Object.keys(PALETTES[0]).map((k) => [k, [0.5, 0.5, 0.5]]));
  const tree = new MeshBuilder();
  tree.bend(0.2, 0, 7);
  OBJECTS.tree(tree, 0, 0, 0, 7, 0, pal, 1, 10);
  const sway = tree.geometry().attributes.sway;
  const pos = tree.geometry().attributes.position;
  let top = 0;
  for (let k = 0; k < sway.count; k++) {
    assert.ok(sway.getX(k) >= 0 && sway.getX(k) <= 0.2 + 1e-6);
    if (pos.getY(k) <= 0) assert.equal(sway.getX(k), 0);
    if (pos.getY(k) > 6) top = Math.max(top, sway.getX(k));
  }
  assert.ok(top > 0.1, `top sways ${top}`);
  const post = new MeshBuilder();
  OBJECTS.post(post, 0, 0, 0, 1.1, 0, pal, 1, 2);
  assert.ok([...post.geometry().attributes.sway.array].every((v) => v === 0));
});

test("tufts grow beside a steppe road, never more than the cap", () => {
  const SEGS = 600;
  const road = {
    segs: SEGS,
    chunkLen: SEGS * 5,
    indexOf: (s) => Math.floor(s / (SEGS * 5)),
    chunk: (k) => ({
      start: k * SEGS * 5, curves: new Float32Array(SEGS), heights: new Float32Array(SEGS + 1),
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [],
      regions: [{ index: 0, start: k * SEGS * 5 - 200, length: SEGS * 5 + 400, kind: 0 }],
    }),
  };
  const world = { segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road };
  const track = new Track(world);
  track.focus(0);
  const names = ["terrain", "road", "decal", "water", "scenery", "shadow", "billboard", "tufts"];
  const materials = { ...Object.fromEntries(names.map((n) => [n, new THREE.MeshBasicMaterial()])), life: {} };
  const chunks = new Chunks(track, world, materials, new THREE.Group());
  const tufts = chunks.build(3).tufts;
  assert.ok(tufts.count > 100 && tufts.count <= MAX_TUFTS, `${tufts.count} tufts`);
  assert.equal(tufts.geometry.attributes.bloom.count, tufts.count);
});
