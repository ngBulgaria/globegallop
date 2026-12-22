// Geometry as plain arrays (M25 D2): what the chunk builder makes, in the
// page or in the chunk worker (chunkworker.js), and what the page turns into
// three.js geometry. Plain typed arrays can be handed from the worker to the
// page without copying (`buffersOf`).
//
// GeoData: { attrs: { name: { array (Float32Array), size } }, index
// (Uint16Array / Uint32Array or null), sphere ([x, y, z, radius]: as
// three.js's computeBoundingSphere finds it), near and far ([first vertex,
// how many]: what to draw close up and far off, when they differ:
// scenery.js MeshBuilder) }.

import * as THREE from "../vendor/three/three.module.js";

/// GeoData from attributes ({ name: [numbers, size] }, left out when null)
/// and an index (numbers or null).
export function geoData(attrs, index = null) {
  const out = {};
  for (const [name, entry] of Object.entries(attrs)) {
    if (!entry) continue;
    const [numbers, size] = entry;
    out[name] = { array: numbers instanceof Float32Array ? numbers : new Float32Array(numbers), size };
  }
  let idx = null;
  if (index) {
    let most = 0;
    for (const i of index) most = Math.max(most, i);
    idx = most > 65535 ? new Uint32Array(index) : new Uint16Array(index);
  }
  return { attrs: out, index: idx, sphere: sphereOf(out.position.array) };
}

/// The bounding sphere of positions (x, y, z, ...): the middle of their box,
/// out to the farthest one.
export function sphereOf(pos) {
  if (!pos.length) return [0, 0, 0, -1];
  const lo = [Infinity, Infinity, Infinity];
  const hi = [-Infinity, -Infinity, -Infinity];
  for (let k = 0; k < pos.length; k += 3) {
    for (let a = 0; a < 3; a++) {
      lo[a] = Math.min(lo[a], pos[k + a]);
      hi[a] = Math.max(hi[a], pos[k + a]);
    }
  }
  const c = [0, 1, 2].map((a) => (lo[a] + hi[a]) / 2);
  let most = 0;
  for (let k = 0; k < pos.length; k += 3) {
    const dx = pos[k] - c[0];
    const dy = pos[k + 1] - c[1];
    const dz = pos[k + 2] - c[2];
    most = Math.max(most, dx * dx + dy * dy + dz * dz);
  }
  return [c[0], c[1], c[2], Math.sqrt(most)];
}

/// A three.js BufferGeometry from GeoData (the arrays are used, not copied).
export function toGeometry(data) {
  const g = new THREE.BufferGeometry();
  for (const [name, { array, size }] of Object.entries(data.attrs)) g.setAttribute(name, new THREE.BufferAttribute(array, size));
  if (data.index) g.setIndex(new THREE.BufferAttribute(data.index, 1));
  const [x, y, z, r] = data.sphere;
  g.boundingSphere = new THREE.Sphere(new THREE.Vector3(x, y, z), r);
  if (data.near) {
    Object.assign(g.userData, { near: data.near, far: data.far });
    g.setDrawRange(...data.near);
  }
  return g;
}

/// The array buffers in GeoData (to hand over without copying).
export function buffersOf(data) {
  const out = Object.values(data.attrs).map((a) => a.array.buffer);
  if (data.index) out.push(data.index.buffer);
  return out;
}
