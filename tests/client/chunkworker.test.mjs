// The chunk worker (M25 D2): the world built there comes out the same as
// built in the page, and late answers are dropped.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { Track } = await import(new URL("js/track.js", dir));
const { Chunks, ChunkWorker } = await import(new URL("js/chunks.js", dir));
const { ChunkWorkerCore } = await import(new URL("js/chunkworker.js", dir));

const SEGS = 600;
const LEN = SEGS * 5;

/// A road with a bit of everything: bends and hills that differ by
/// stretch, towns and forest, rocks, mud, pads, ramps, a cliff, a broken
/// bridge, a rockfall site and billboards.
function richWorld() {
  const cache = new Map();
  const road = {
    segs: SEGS,
    chunkLen: LEN,
    indexOf: (s) => Math.floor(s / LEN),
    chunk(k) {
      if (cache.has(k)) return cache.get(k);
      const start = k * LEN;
      const curves = new Float32Array(SEGS);
      const heights = new Float32Array(SEGS + 1);
      for (let i = 0; i < SEGS; i++) curves[i] = 0.004 * Math.sin((i + k * 37) / 23);
      for (let i = 0; i <= SEGS; i++) heights[i] = 8 * Math.sin((i + k * SEGS) / 90);
      const c = {
        k, start, end: start + LEN, curves, heights,
        obstacles: [
          { kind: 0, s: start + 120, len: 1, xMin: -2, xMax: -1 },
          { kind: 1, s: start + 260, len: 12, xMin: 1, xMax: 4 },
          { kind: 2, s: start + 330, len: 5, xMin: -3, xMax: 0 },
          { kind: 3, s: start + 420, len: 6, xMin: 0, xMax: 3 },
        ],
        cliffs: [{ s: start + 700, drop: 4 }],
        sites: [{ id: k * 10 + 1, kind: 1, s: start + 520, side: 1 }],
        stampedes: [],
        bridges: [{ s: start + 900, len: 10, beamMin: -1, beamMax: 1 }],
        rain: [],
        billboards: [{ slot: k * 50 + 1, s: start + 180, x: 14 }],
        regions: [
          { index: 2 * k, start: start - 200, length: LEN / 2 + 200, kind: 4 },
          { index: 2 * k + 1, start: start + LEN / 2, length: LEN / 2 + 200, kind: 3 },
        ],
      };
      cache.set(k, c);
      return c;
    },
  };
  return { segLen: 5, halfWidth: 7, rumbleWidth: 0.9, hazardNumbers: [1.4, 12, 25, 10, 12], lap: null, road };
}

function materials() {
  const names = ["terrain", "road", "decal", "water", "scenery", "shadow", "billboard", "tufts"];
  return { ...Object.fromEntries(names.map((n) => [n, new THREE.MeshBasicMaterial()])), life: {} };
}

/// A stand-in for the Worker: runs the worker's code here, with messages
/// copied as postMessage copies them; answers wait for `deliver`.
function fakePort(core = new ChunkWorkerCore()) {
  const port = {
    waiting: [],
    posted: [],
    postMessage(msg) {
      port.posted.push(msg);
      const out = core.handle(structuredClone(msg));
      if (out) port.waiting.push(structuredClone(out.answer));
    },
    deliver() {
      for (const data of port.waiting.splice(0)) port.onmessage({ data });
    },
  };
  return port;
}

/// Lets `chunks` ask for and receive what is around `camU` until it is all there.
function fill(chunks, port, camU, track) {
  for (let frame = 0; frame < 200; frame++) {
    track.focus(camU);
    if (chunks.update(camU, 40, 1000, { x: 0, z: 0 }) === Infinity) return frame;
    port.deliver();
  }
  throw new Error("never filled");
}

function sameChunk(a, b, c) {
  assert.deepEqual(Object.keys(a.geos), Object.keys(b.geos), `chunk ${c}`);
  for (const name of Object.keys(a.geos)) {
    const [ga, gb] = [a.geos[name], b.geos[name]];
    assert.deepEqual(Object.keys(ga.attributes), Object.keys(gb.attributes), `${c} ${name}`);
    for (const attr of Object.keys(ga.attributes)) {
      assert.deepEqual(ga.attributes[attr].array, gb.attributes[attr].array, `chunk ${c} ${name} ${attr}`);
    }
    assert.deepEqual(ga.index?.array, gb.index?.array, `chunk ${c} ${name} index`);
    assert.deepEqual(ga.boundingSphere, gb.boundingSphere, `chunk ${c} ${name} sphere`);
    assert.deepEqual(ga.userData, gb.userData, `chunk ${c} ${name} near and far`);
  }
  assert.equal(a.tufts?.count, b.tufts?.count);
  assert.deepEqual(Object.keys(a.life), Object.keys(b.life), `chunk ${c} life`);
  for (const [kind, mesh] of Object.entries(a.life)) {
    const places = (m) => (m.instanceMatrix ?? m.geometry.attributes.position).array;
    assert.deepEqual(places(mesh), places(b.life[kind]), `chunk ${c} ${kind}`);
  }
  if (a.tufts) assert.deepEqual(a.tufts.instanceMatrix.array, b.tufts.instanceMatrix.array);
  assert.equal(a.ox, b.ox);
  assert.equal(a.oz, b.oz);
}

test("chunks built in the worker are the same as built in the page", () => {
  const world = richWorld();
  // The page's road laid out with some history: forward a long way, then back.
  const track = new Track(world);
  for (const s of [500, 4000, 7000, 10_500, 6050]) track.focus(s);
  const port = fakePort();
  const chunks = new Chunks(track, world, materials(), new THREE.Group(), new ChunkWorker(port));
  const frames = fill(chunks, port, 6050, track);
  assert.ok(frames > 3, `${frames} frames`);
  assert.ok(chunks.worker, "the worker still builds");
  // The same, built in the page from the same road.
  const inPage = new Chunks(track, world, materials(), new THREE.Group());
  const built = [...chunks.chunks.keys()];
  assert.ok(built.length >= 10, `${built.length} chunks`);
  for (const c of built) sameChunk(chunks.chunks.get(c), inPage.build(c), c);
  // With a broken bridge among them (river water and its timber).
  assert.ok(built.some((c) => chunks.chunks.get(c).geos.water), "a river");
  assert.ok(built.some((c) => chunks.chunks.get(c).geos.billboard), "a billboard");
});

test("the worker is sent each stretch of road data once, and told to drop far ones", () => {
  const world = richWorld();
  const track = new Track(world);
  const port = fakePort();
  const chunks = new Chunks(track, world, materials(), new THREE.Group(), new ChunkWorker(port));
  fill(chunks, port, 500, track);
  fill(chunks, port, 9000, track);
  const sent = port.posted.filter((m) => m.type === "build").flatMap((m) => m.roads.map((r) => r.k));
  assert.equal(new Set(sent).size, sent.length, `${sent}`);
  const dropped = port.posted.filter((m) => m.type === "build").flatMap((m) => m.drop);
  assert.ok(dropped.includes(-2), `${dropped}`);
});

test("answers for an earlier road layout or an earlier world are dropped", () => {
  const world = richWorld();
  const track = new Track(world);
  const port = fakePort();
  const worker = new ChunkWorker(port);
  const chunks = new Chunks(track, world, materials(), new THREE.Group(), worker);
  track.focus(500);
  chunks.update(500, 40, 1000, { x: 0, z: 0 });
  assert.equal(port.waiting.length, 2); // asked for two
  // A jump far away lays the road out afresh before the answers come.
  track.focus(60_000);
  port.deliver();
  chunks.update(60_000, 40, 1000, { x: 0, z: 0 });
  assert.equal(chunks.chunks.size, 0);
  // The next world starts while answers for this one are on their way.
  port.deliver();
  chunks.update(60_000, 40, 1000, { x: 0, z: 0 });
  const next = new Chunks(track, world, materials(), new THREE.Group(), worker);
  port.deliver();
  assert.equal(chunks.arrived.length, 0);
  assert.equal(next.arrived.length, 0);
  // Its own answers do come.
  next.update(60_000, 40, 1000, { x: 0, z: 0 });
  port.deliver();
  next.update(60_000, 40, 1000, { x: 0, z: 0 });
  assert.ok(next.chunks.size >= 2);
});

test("when the worker can't build, the page does", () => {
  const world = richWorld();
  const track = new Track(world);
  const port = fakePort();
  const worker = new ChunkWorker(port);
  const chunks = new Chunks(track, world, materials(), new THREE.Group(), worker);
  track.focus(500);
  chunks.update(500, 40, 1000, { x: 0, z: 0 });
  const warn = console.warn;
  console.warn = () => {};
  try {
    port.onerror({ message: "no modules in workers here" });
  } finally {
    console.warn = warn;
  }
  assert.equal(chunks.worker, null);
  // The page builds what is near at once again (covered: bit by bit).
  chunks.update(500, 40, 1000, { x: 0, z: 0 });
  assert.ok(chunks.chunks.has(Math.floor(500 / chunks.span)));
  // And the next world doesn't try the worker again.
  assert.equal(new Chunks(track, world, materials(), new THREE.Group(), worker).worker, null);
});
