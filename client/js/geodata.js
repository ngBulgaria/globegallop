// Geometry as plain arrays (M25 D2): what the chunk builder makes, in the
// page or in the chunk worker (chunkworker.js), and what the page turns into
// three.js geometry. Plain typed arrays can be handed from the worker to the
// page without copying (`buffersOf`).
//
// GeoData: { attrs: { name: { array (Float32Array; others: `compact`), size,
// normalized, parts ({ name: [size, from] }: several in one array) } }, index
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

/// The scenery's GeoData in less memory (M48 B), 24 bytes a vertex instead
/// of 40: normals in bytes (its faces are flat: under half a degree off),
/// colour and sway together as half floats (exact to a thousandth, in the
/// dark too). In fours, as graphics chips like them.
export function compact(data) {
  const { position, normal, color, sway } = data.attrs;
  const n = sway.array.length;
  const nor = new Int8Array(n * 4);
  const tint = new Uint16Array(n * 4);
  const half = THREE.DataUtils.toHalfFloat;
  for (let k = 0; k < n; k++) {
    for (let a = 0; a < 3; a++) {
      nor[k * 4 + a] = Math.round(normal.array[k * 3 + a] * 127);
      tint[k * 4 + a] = half(color.array[k * 3 + a]);
    }
    tint[k * 4 + 3] = half(sway.array[k]);
  }
  const attrs = {
    position, normal: { array: nor, size: 4, normalized: true },
    tint: { array: tint, size: 4, parts: { color: [3, 0], sway: [1, 3] } },
  };
  return { ...data, attrs };
}

/// A three.js BufferGeometry from GeoData (the arrays are used, not copied).
export function toGeometry(data) {
  const g = new THREE.BufferGeometry();
  for (const [name, { array, size, normalized, parts }] of Object.entries(data.attrs)) {
    if (!parts) {
      g.setAttribute(name, new THREE.BufferAttribute(array, size, normalized));
      continue;
    }
    const shared = new THREE.InterleavedBuffer(array, size);
    shared.isFloat16BufferAttribute = true; // how three.js knows half floats
    for (const [part, [wide, from]] of Object.entries(parts)) {
      g.setAttribute(part, new THREE.InterleavedBufferAttribute(shared, wide, from));
    }
  }
  if (data.index) g.setIndex(new THREE.BufferAttribute(data.index, 1));
  const [x, y, z, r] = data.sphere;
  g.boundingSphere = new THREE.Sphere(new THREE.Vector3(x, y, z), r);
  if (data.near) {
    Object.assign(g.userData, { near: data.near, far: data.far });
    g.setDrawRange(...data.near);
  }
  return g;
}

/// Lets go of the page's copy of a geometry once the graphics chip has its
/// own (M48 B). It can't be sent again: when the chip loses its copy, build
/// it anew (render.js, `webglcontextrestored`).
export function freeOnceSent(geometry) {
  const free = function () {
    this.array = null;
  };
  for (const a of Object.values(geometry.attributes)) (a.data ?? a).onUpload(free);
  geometry.index?.onUpload(free);
}

/// The array buffers in GeoData (to hand over without copying).
export function buffersOf(data) {
  const out = Object.values(data.attrs).map((a) => a.array.buffer);
  if (data.index) out.push(data.index.buffer);
  return out;
}
