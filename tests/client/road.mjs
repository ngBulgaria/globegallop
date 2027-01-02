// A made-up world for the tests that draw one, without the WASM game.
import * as THREE from "../../client/vendor/three/three.module.js";

/// Road pieces (5 m) in a stretch.
export const SEGS = 600;
const LEN = SEGS * 5;

/// A world of one region kind with nothing on its road, every 3 km stretch
/// with the same curves and heights (straight and flat if not given).
export function worldOf(kind, { curves = new Float32Array(SEGS), heights = new Float32Array(SEGS + 1) } = {}) {
  const road = {
    segs: SEGS,
    chunkLen: LEN,
    indexOf: (s) => Math.floor(s / LEN),
    chunk: (k) => ({
      start: k * LEN, curves, heights,
      obstacles: [], cliffs: [], sites: [], bridges: [], rain: [], billboards: [],
      regions: [{ index: 0, start: k * LEN - 200, length: LEN + 400, kind }],
    }),
  };
  return { segLen: 5, halfWidth: 7, rumbleWidth: 0.9, lap: null, road };
}

/// Heights of a hilly road: each piece a different slope.
export function hills() {
  const heights = new Float32Array(SEGS + 1);
  for (let i = 1; i <= SEGS; i++) heights[i] = heights[i - 1] + 5 * 0.1 * Math.sin(i * 0.7);
  return heights;
}

/// Plain stand-ins for the world's materials (client/js/materials.js).
export function materials() {
  const names = ["terrain", "road", "decal", "water", "scenery", "shadow", "billboard", "tufts"];
  return { ...Object.fromEntries(names.map((n) => [n, new THREE.MeshBasicMaterial()])), life: {} };
}
