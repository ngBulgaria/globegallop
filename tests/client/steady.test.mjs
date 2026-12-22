// A steady view (M33 B): the road's path and the camera's height bend where
// the road's 5 m pieces meet, and horses hop softly, once a stride.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const { Track } = await import(new URL("js/track.js", dir));
const { hopOf } = await import(new URL("js/models.js", dir));

const SEGS = 600;

/// Tight bends of changing radius (80 m at the tightest) over hills.
function winding() {
  const curves = new Float32Array(SEGS);
  const heights = new Float32Array(SEGS + 1);
  for (let i = 0; i < SEGS; i++) curves[i] = Math.sin(i / 9) / 80;
  for (let i = 1; i <= SEGS; i++) heights[i] = heights[i - 1] + 5 * 0.1 * Math.sin(i * 0.7);
  const road = {
    segs: SEGS,
    chunkLen: SEGS * 5,
    indexOf: (s) => Math.floor(s / (SEGS * 5)),
    chunk: (k) => ({
      start: k * SEGS * 5, curves, heights,
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [],
      regions: [{ index: 0, start: k * SEGS * 5 - 200, length: SEGS * 5 + 400, kind: 0 }],
    }),
  };
  const track = new Track({ segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road });
  track.focus(0);
  return track;
}

/// Which way (rad) the path runs from s to s + d.
function way(track, s, d) {
  const a = track.place(s, 0, 0, {});
  const b = track.place(s + d, 0, 0, {});
  return Math.atan2(b.x - a.x, a.z - b.z);
}

test("the path doesn't turn at once where two pieces of road meet", () => {
  const track = winding();
  for (let i = 10; i < 200; i++) {
    const turn = way(track, i * 5, 0.01) - way(track, i * 5 - 0.01, 0.01);
    assert.ok(Math.abs(turn) < 1e-3, `piece ${i}: ${turn} rad`);
  }
});

test("the path still runs through every joint, as long as before", () => {
  const track = winding();
  for (let i = 10; i < 200; i++) {
    const { x, z } = track.point(i);
    const p = track.place(i * 5, 0, 0, {});
    assert.ok(Math.hypot(p.x - x, p.z - z) < 1e-6);
    const a = track.place(i * 5 + 2, 0, 0, {});
    const b = track.place(i * 5 + 3, 0, 0, {});
    assert.ok(Math.abs(Math.hypot(b.x - a.x, b.z - a.z) - 1) < 0.01, `piece ${i}`);
  }
});

test("the camera's height is rounded at the joints and stays near the road's", () => {
  const track = winding();
  const slope = (s) => (track.smoothHeight(s + 0.01) - track.smoothHeight(s)) / 0.01;
  for (let i = 10; i < 200; i++) {
    const s = i * 5;
    assert.ok(Math.abs(slope(s) - slope(s - 0.01)) < 1e-3, `piece ${i}`);
    assert.ok(Math.abs(track.smoothHeight(s) - track.roadHeight(s)) < 0.15, `piece ${i}`);
    const mid = s + 2.5; // where the rounding of two joints meets
    assert.ok(Math.abs(track.smoothHeight(mid + 1e-6) - track.smoothHeight(mid - 1e-6)) < 1e-4);
  }
});

test("a horse hops once a stride at a canter and a gallop, with no sharp turn at the bottom", () => {
  const near = 0.05; // rad from the bottom
  for (const g of [2, 3]) {
    assert.equal(hopOf(g, 0), 0);
    assert.equal(hopOf(g, Math.PI), 1);
    assert.ok(hopOf(g, near) < 0.001 && hopOf(g, -near) < 0.001);
  }
  assert.equal(hopOf(1, Math.PI / 2), 1); // a trot: twice a stride
  assert.ok(hopOf(1, Math.PI) < 1e-9);
});
