// Horses tilt smoothly on hills (M24 C): Track.smoothSlope in client/js/track.js.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const { Track } = await import(new URL("js/track.js", dir));

const SEGS = 600;

/// A straight road over hills: each 5 m segment a different slope.
function hilly() {
  const heights = new Float32Array(SEGS + 1);
  for (let i = 1; i <= SEGS; i++) heights[i] = heights[i - 1] + 5 * 0.1 * Math.sin(i * 0.7);
  const road = {
    segs: SEGS,
    chunkLen: SEGS * 5,
    indexOf: (s) => Math.floor(s / (SEGS * 5)),
    chunk: (k) => ({
      start: k * SEGS * 5, curves: new Float32Array(SEGS), heights,
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [],
      regions: [{ index: 0, start: k * SEGS * 5 - 200, length: SEGS * 5 + 400, kind: 0 }],
    }),
  };
  const track = new Track({ segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road });
  track.focus(0);
  return track;
}

test("in the middle of a segment the smooth slope is the segment's own", () => {
  const track = hilly();
  for (let i = 10; i < 30; i++) {
    const s = (i + 0.5) * 5;
    assert.ok(Math.abs(track.smoothSlope(s) - track.roadSlope(s)) < 1e-6, `segment ${i}`);
  }
});

test("the smooth slope doesn't jump where one segment meets the next", () => {
  const track = hilly();
  for (let i = 10; i < 30; i++) {
    const s = i * 5;
    const jump = Math.abs(track.smoothSlope(s + 0.01) - track.smoothSlope(s - 0.01));
    const raw = Math.abs(track.roadSlope(s + 0.01) - track.roadSlope(s - 0.01));
    assert.ok(jump < 0.01, `segment ${i}: ${jump}`);
    if (raw > 0.02) assert.ok(jump < raw / 5, `segment ${i}: ${jump} vs ${raw}`);
  }
});
