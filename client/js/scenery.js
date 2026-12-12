// Low-poly roadside objects, merged into one mesh per road chunk. Shapes are
// flat-shaded triangles with vertex colours (linear 0-1), built once when a
// chunk is first needed. Everything here is decoration: none of it touches
// the game rules.

import * as THREE from "../vendor/three/three.module.js";
import { hash } from "./track.js";

// ---- Unit shapes (triangle lists: x, y, z per vertex) -------------------------

/// Cone: radius 1 base at y = 0, apex at y = 1.
function cone(seg) {
  const out = [];
  for (let j = 0; j < seg; j++) {
    const a0 = (j / seg) * Math.PI * 2;
    const a1 = ((j + 1) / seg) * Math.PI * 2;
    out.push(Math.cos(a0), 0, Math.sin(a0), 0, 1, 0, Math.cos(a1), 0, Math.sin(a1));
  }
  return { tris: out, y0: 0, y1: 1 };
}

/// Cylinder: radius 1 at y = 0, `top` at y = 1, with a top cap.
function cylinder(seg, top = 1) {
  const out = [];
  for (let j = 0; j < seg; j++) {
    const a0 = (j / seg) * Math.PI * 2;
    const a1 = ((j + 1) / seg) * Math.PI * 2;
    const c0 = Math.cos(a0);
    const s0 = Math.sin(a0);
    const c1 = Math.cos(a1);
    const s1 = Math.sin(a1);
    out.push(c0, 0, s0, c0 * top, 1, s0 * top, c1, 0, s1);
    out.push(c1, 0, s1, c0 * top, 1, s0 * top, c1 * top, 1, s1 * top);
    out.push(0, 1, 0, c1 * top, 1, s1 * top, c0 * top, 1, s0 * top);
  }
  return { tris: out, y0: 0, y1: 1 };
}

/// Icosahedron of radius 1 around the origin; `jitter` dents the corners.
function ico(jitter = 0, salt = 0) {
  const t = (1 + Math.sqrt(5)) / 2;
  const v = [
    [-1, t, 0], [1, t, 0], [-1, -t, 0], [1, -t, 0], [0, -1, t], [0, 1, t],
    [0, -1, -t], [0, 1, -t], [t, 0, -1], [t, 0, 1], [-t, 0, -1], [-t, 0, 1],
  ].map((p, i) => {
    const len = Math.hypot(...p);
    const k = (1 - jitter / 2 + (jitter * (hash(i * 97 + salt) % 1000)) / 1000) / len;
    return p.map((c) => c * k);
  });
  const f = [
    [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2],
    [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5],
    [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
  ];
  const out = [];
  for (const [a, b, c] of f) out.push(...v[a], ...v[b], ...v[c]);
  return { tris: out, y0: -1, y1: 1 };
}

/// Box centred on the origin, 1 m each way.
function box() {
  const out = [];
  const q = (a, b, c, d) => out.push(...a, ...b, ...c, ...a, ...c, ...d);
  const p = (x, y, z) => [x - 0.5, y - 0.5, z - 0.5];
  q(p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1));
  q(p(1, 0, 0), p(0, 0, 0), p(0, 1, 0), p(1, 1, 0));
  q(p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0));
  q(p(1, 0, 1), p(1, 0, 0), p(1, 1, 0), p(1, 1, 1));
  q(p(0, 1, 1), p(1, 1, 1), p(1, 1, 0), p(0, 1, 0));
  q(p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1));
  return { tris: out, y0: -0.5, y1: 0.5 };
}

/// A wedge 1 m each way: the slope rises from the back (z = +0.5) to a
/// vertical face at the front (z = -0.5, the lip; -z is forward along the
/// road at yaw = the road's).
function wedge() {
  const out = [];
  const q = (a, b, c, d) => out.push(...a, ...b, ...c, ...a, ...c, ...d);
  q([-0.5, 0, 0.5], [0.5, 0, 0.5], [0.5, 1, -0.5], [-0.5, 1, -0.5]);
  q([-0.5, 0, -0.5], [0.5, 0, -0.5], [0.5, 1, -0.5], [-0.5, 1, -0.5]);
  for (const x of [-0.5, 0.5]) out.push(x, 0, 0.5, x, 0, -0.5, x, 1, -0.5);
  return { tris: out, y0: 0, y1: 1 };
}

/// Ramp size, as in shared tuning.rs (RAMP_LENGTH, RAMP_WIDTH, RAMP_HEIGHT).
export const RAMP = { length: 4, width: 3, height: 1.2 };
/// The race track's gate, metres: between its posts, up to the board (over
/// the camera), and the board with its rows of squares.
const GATE = { width: 20, height: 7, board: 1.8, rows: 2 };

/// A roof: a triangular prism 1 m wide (x), 1 m long (z, its ridge) and 1 m
/// high, standing on y = 0.
function prism() {
  const out = [];
  const q = (a, b, c, d) => out.push(...a, ...b, ...c, ...a, ...c, ...d);
  q([-0.5, 0, -0.5], [-0.5, 0, 0.5], [0, 1, 0.5], [0, 1, -0.5]);
  q([0.5, 0, -0.5], [0.5, 0, 0.5], [0, 1, 0.5], [0, 1, -0.5]);
  for (const z of [-0.5, 0.5]) out.push(-0.5, 0, z, 0.5, 0, z, 0, 1, z);
  return { tris: out, y0: 0, y1: 1 };
}

/// A grass blade: one triangle, base 1 wide at y = 0, tip at y = 1.
function blade() {
  return { tris: [-0.5, 0, 0, 0.5, 0, 0, 0.15, 1, 0], y0: 0, y1: 1 };
}

const CONE4 = cone(4);
const CONE7 = cone(7);
const CONE10 = cone(10);
const CYL4 = cylinder(4);
const CYL6 = cylinder(6);
const CYL8 = cylinder(8);
const CYL10 = cylinder(10);
const SPIRE = cylinder(7, 0.6);
const ICO = ico();
const ROCKS = [ico(0.45, 1), ico(0.45, 2), ico(0.45, 3), ico(0.45, 4)];
export const BOX = box();
const BLADE = blade();
const WEDGE = wedge();
const PRISM = prism();

// ---- Builder -------------------------------------------------------------------

// How far each kind of plant sways in the wind at its top (M24 B): m per m
// of its size, and how high its top is (share of its size). Anything not
// here stands still: buildings, posts, boards, rocks, cacti.
export const FLEX = {
  tree: [0.025, 1], pine: [0.02, 1], snowpine: [0.015, 1], bush: [0.06, 0.5], tuft: [0.12, 1],
  deadbush: [0.05, 0.7],
};

/// Collects transformed, coloured triangles into one BufferGeometry, with
/// how far each vertex sways in the wind (nature.js `swaying`).
export class MeshBuilder {
  constructor() {
    this.size = 0; // numbers in each of pos, nor, col (sway has one a vertex)
    this.pos = new Float32Array(4096);
    this.nor = new Float32Array(4096);
    this.col = new Float32Array(4096);
    this.sway = new Float32Array(Math.ceil(4096 / 3));
    this.bend(0);
  }

  /// What is added from now on sways `amount` m at height `top` above `base`
  /// (y), less lower down, not at all below `base`; 0: stands still.
  bend(amount, base = 0, top = 1) {
    this.flex = amount;
    this.flexBase = base;
    this.flexTop = top;
  }

  /// Makes room for `more` numbers (towns have hundreds of thousands:
  /// plain arrays grown one by one and converted at the end were slow).
  grow(more) {
    const need = this.size + more;
    if (need <= this.pos.length) return;
    const room = Math.max(need, this.pos.length * 2);
    for (const name of ["pos", "nor", "col"]) {
      const bigger = new Float32Array(room);
      bigger.set(this[name]);
      this[name] = bigger;
    }
    const sway = new Float32Array(Math.ceil(room / 3));
    sway.set(this.sway);
    this.sway = sway;
  }

  /// Adds `shape` scaled by (sx, sy, sz), rotated (roll about z, pitch
  /// about x, then yaw about y) and moved to (x, y, z). Colours run from
  /// `color` at the shape's bottom to `top` at its top.
  add(shape, t, color, top = color) {
    const { tris, y0, y1 } = shape;
    const sx = t.sx ?? 1;
    const sy = t.sy ?? 1;
    const sz = t.sz ?? 1;
    const cy = Math.cos(t.yaw ?? 0);
    const syw = Math.sin(t.yaw ?? 0);
    const cp = Math.cos(t.pitch ?? 0);
    const sp = Math.sin(t.pitch ?? 0);
    const cr = Math.cos(t.roll ?? 0);
    const sr = Math.sin(t.roll ?? 0);
    const v = [0, 0, 0, 0, 0, 0, 0, 0, 0];
    const k = [0, 0, 0];
    this.grow(tris.length);
    const { pos, nor, col, sway, flex, flexBase, flexTop } = this;
    let n = this.size;
    for (let o = 0; o < tris.length; o += 9) {
      for (let j = 0; j < 3; j++) {
        let x = tris[o + j * 3] * sx;
        let y = tris[o + j * 3 + 1] * sy;
        let z = tris[o + j * 3 + 2] * sz;
        k[j] = (tris[o + j * 3 + 1] - y0) / (y1 - y0);
        // roll (z), pitch (x), yaw (y)
        let nx = x * cr - y * sr;
        let ny = x * sr + y * cr;
        x = nx;
        y = ny;
        ny = y * cp - z * sp;
        const nz = y * sp + z * cp;
        y = ny;
        z = nz;
        nx = x * cy + z * syw;
        z = -x * syw + z * cy;
        x = nx;
        v[j * 3] = x + t.x;
        v[j * 3 + 1] = y + t.y;
        v[j * 3 + 2] = z + t.z;
      }
      // Flat normal from the winding (the material is double-sided, which
      // flips it for faces seen from behind, so winding never matters).
      const ax = v[3] - v[0], ay = v[4] - v[1], az = v[5] - v[2];
      const bx = v[6] - v[0], by = v[7] - v[1], bz = v[8] - v[2];
      let nx = ay * bz - az * by;
      let ny = az * bx - ax * bz;
      let nz = ax * by - ay * bx;
      const len = Math.hypot(nx, ny, nz) || 1;
      nx /= len;
      ny /= len;
      nz /= len;
      for (let j = 0; j < 3; j++, n += 3) {
        pos[n] = v[j * 3];
        pos[n + 1] = v[j * 3 + 1];
        pos[n + 2] = v[j * 3 + 2];
        nor[n] = nx;
        nor[n + 1] = ny;
        nor[n + 2] = nz;
        const f = Math.min(1, Math.max(0, k[j]));
        col[n] = color[0] + (top[0] - color[0]) * f;
        col[n + 1] = color[1] + (top[1] - color[1]) * f;
        col[n + 2] = color[2] + (top[2] - color[2]) * f;
        const up = flex ? Math.min(1, Math.max(0, (v[j * 3 + 1] - flexBase) / flexTop)) : 0;
        sway[n / 3] = flex * up * up;
      }
    }
    this.size = n;
  }

  get empty() {
    return this.size === 0;
  }

  geometry() {
    const g = new THREE.BufferGeometry();
    const attribute = (numbers) => new THREE.BufferAttribute(numbers.slice(0, this.size), 3);
    g.setAttribute("position", attribute(this.pos));
    g.setAttribute("normal", attribute(this.nor));
    g.setAttribute("color", attribute(this.col));
    g.setAttribute("sway", new THREE.BufferAttribute(this.sway.slice(0, this.size / 3), 1));
    g.computeBoundingSphere();
    return g;
  }
}

/// Soft round shadows lying on the ground (a textured quad each).
export class ShadowBuilder {
  constructor() {
    this.pos = [];
    this.uv = [];
  }

  /// A shadow of radius `rx` across and `rz` along, centred at (x, y, z).
  add(x, y, z, rx, rz = rx, yaw = 0) {
    const c = Math.cos(yaw);
    const s = Math.sin(yaw);
    const corner = (u, v) => {
      const lx = (u * 2 - 1) * rx;
      const lz = (v * 2 - 1) * rz;
      this.pos.push(x + lx * c + lz * s, y, z - lx * s + lz * c);
      this.uv.push(u, v);
    };
    corner(0, 0);
    corner(0, 1);
    corner(1, 1);
    corner(0, 0);
    corner(1, 1);
    corner(1, 0);
  }

  get empty() {
    return this.pos.length === 0;
  }

  geometry() {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(this.pos, 3));
    g.setAttribute("uv", new THREE.Float32BufferAttribute(this.uv, 2));
    g.computeBoundingSphere();
    return g;
  }
}

// ---- Objects -------------------------------------------------------------------

function shade(c, f) {
  return [c[0] * f, c[1] * f, c[2] * f];
}

/// A point `ox` across and `oz` along an object turned by `yaw` (as
/// MeshBuilder turns shapes), from (x, z).
function turned(x, z, yaw, ox, oz) {
  const c = Math.cos(yaw);
  const s = Math.sin(yaw);
  return [x + ox * c + oz * s, z - ox * s + oz * c];
}

/// 0-1 from bits of a hash (for sizes and picks that stay put).
function bits(h, shift, n = 1000) {
  return ((h >>> shift) % n) / n;
}

/// How far buildings reach below the ground, so slopes never show a gap.
const SINK = 2;

/// A flat-roofed block w × d, `top` m tall, from `color` at the foot to
/// `topColor`.
function block(b, x, y, z, w, d, top, yaw, color, topColor = color) {
  b.add(BOX, { x, y: y + (top - SINK) / 2, z, sx: w, sy: top + SINK, sz: d, yaw }, color, topColor);
}

/// A row of windows round a block (a dark band through it, poking out of
/// every face), `n` panes along each long side, at height `at`.
function windows(b, x, y, z, w, d, at, n, yaw, color, pane = 1.2) {
  for (let k = 0; k < n; k++) {
    const oz = ((k + 0.5) / n - 0.5) * d;
    const [px, pz] = turned(x, z, yaw, 0, oz);
    b.add(BOX, { x: px, y: y + at, z: pz, sx: w + 0.12, sy: pane, sz: Math.min(1, d / n * 0.5), yaw }, color);
  }
}

/// Each object: (builder, x, y, z on the ground, size m, yaw, palette
/// (linear colours), h (a hash for variation), far (m from the road)).
/// Returns the radius of its shadow (0 for none).
export const OBJECTS = {
  pine(b, x, y, z, s, yaw, c) {
    b.add(CYL6, { x, y, z, sx: 0.05 * s, sy: 0.3 * s, sz: 0.05 * s, yaw }, shade(c.trunk, 0.8), c.trunk);
    for (const [y0, r, h] of [[0.16, 0.34, 0.46], [0.38, 0.27, 0.4], [0.58, 0.19, 0.42]]) {
      b.add(CONE7, { x, y: y + y0 * s, z, sx: r * s, sy: h * s, sz: r * s, yaw: yaw + y0 * 5 },
        shade(c.pine, 0.6), shade(c.pine, 1.15));
    }
    return 0.32 * s;
  },
  snowpine(b, x, y, z, s, yaw, c) {
    b.add(CYL6, { x, y, z, sx: 0.05 * s, sy: 0.3 * s, sz: 0.05 * s, yaw }, shade(c.trunk, 0.8), c.trunk);
    for (const [y0, r, h] of [[0.16, 0.34, 0.46], [0.38, 0.27, 0.4], [0.58, 0.19, 0.42]]) {
      b.add(CONE7, { x, y: y + y0 * s, z, sx: r * s, sy: h * s, sz: r * s, yaw: yaw + y0 * 5 },
        shade(c.pine, 0.6), c.pine);
      // Snow lying on the upper half of each tier.
      b.add(CONE7, { x, y: y + (y0 + h * 0.48) * s, z, sx: r * 0.54 * s, sy: h * 0.54 * s, sz: r * 0.54 * s,
        yaw: yaw + y0 * 5 }, c.snowShade, c.snow);
    }
    return 0.32 * s;
  },
  tree(b, x, y, z, s, yaw, c, h, far) {
    b.add(CYL6, { x, y, z, sx: 0.06 * s, sy: 0.55 * s, sz: 0.06 * s, yaw }, shade(c.trunk, 0.7), c.trunk);
    const tint = 0.9 + (h % 20) / 100;
    const low = shade(c.leaf, 0.62 * tint);
    const high = shade(c.leaf, 1.15 * tint);
    if (far > 40) {
      b.add(ICO, { x, y: y + 0.66 * s, z, sx: 0.33 * s, sy: 0.3 * s, sz: 0.33 * s, yaw }, low, high);
      return 0.34 * s;
    }
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    for (const [ox, oy, oz, r] of [[0, 0.7, 0, 0.29], [0.18, 0.56, 0.06, 0.21], [-0.16, 0.58, -0.07, 0.22]]) {
      b.add(ICO, { x: x + (ox * cy + oz * sy) * s, y: y + oy * s, z: z + (-ox * sy + oz * cy) * s,
        sx: r * s, sy: r * 0.9 * s, sz: r * s, yaw: yaw + ox * 9 }, low, high);
    }
    return 0.34 * s;
  },
  bush(b, x, y, z, s, yaw, c) {
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    for (const [ox, oz, r] of [[-0.18, 0, 0.3], [0.2, 0.05, 0.33], [0, -0.15, 0.26]]) {
      b.add(ICO, { x: x + (ox * cy + oz * sy) * s, y: y + r * 0.6 * s, z: z + (-ox * sy + oz * cy) * s,
        sx: r * s, sy: r * 0.8 * s, sz: r * s, yaw: yaw + ox * 7 }, shade(c.bush, 0.65), shade(c.bush, 1.1));
    }
    return 0.4 * s;
  },
  rock(b, x, y, z, s, yaw, c, h) {
    b.add(ROCKS[h % 4], { x, y: y + 0.12 * s, z, sx: 0.55 * s, sy: 0.38 * s, sz: 0.48 * s, yaw },
      shade(c.rock, 0.7), shade(c.rock, 1.12));
    return 0.5 * s;
  },
  post(b, x, y, z, s, yaw, c) {
    b.add(BOX, { x, y: y + 0.5 * s, z, sx: 0.12, sy: s, sz: 0.12, yaw }, shade(c.post, 0.85), c.post);
    b.add(BOX, { x, y: y + 0.9 * s, z, sx: 0.13, sy: 0.18, sz: 0.13, yaw }, c.postTop);
    return 0;
  },
  tuft(b, x, y, z, s, yaw, c, h) {
    for (let k = 0; k < 5; k++) {
      const hk = hash(h + k * 31);
      b.add(BLADE, { x: x + ((hk % 100) / 100 - 0.5) * 0.4 * s, y, z: z + (((hk >>> 8) % 100) / 100 - 0.5) * 0.4 * s,
        sx: 0.14 * s, sy: (0.55 + ((hk >>> 16) % 50) / 100) * s, sz: 1, yaw: yaw + k * 1.3 },
      shade(c.tuft, 0.6), shade(c.tuft, 1.1));
    }
    return 0;
  },
  tent(b, x, y, z, s, yaw, c) {
    b.add(CYL10, { x, y, z, sx: 0.5 * s, sy: 0.42 * s, sz: 0.5 * s, yaw }, shade(c.tent, 0.8), c.tent);
    b.add(CONE10, { x, y: y + 0.4 * s, z, sx: 0.56 * s, sy: 0.42 * s, sz: 0.56 * s, yaw }, c.tent, shade(c.tent, 1.08));
    b.add(CYL10, { x, y: y + 0.36 * s, z, sx: 0.505 * s, sy: 0.06 * s, sz: 0.505 * s, yaw }, c.tentTrim);
    b.add(CYL6, { x, y: y + 0.8 * s, z, sx: 0.05 * s, sy: 0.08 * s, sz: 0.05 * s, yaw }, c.tentTrim);
    // Door.
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    b.add(BOX, { x: x + 0.5 * s * sy, y: y + 0.16 * s, z: z + 0.5 * s * cy, sx: 0.2 * s, sy: 0.32 * s, sz: 0.04 * s, yaw },
      shade(c.tentTrim, 0.8));
    return 0.6 * s;
  },
  cactus(b, x, y, z, s, yaw, c) {
    const lo = shade(c.cactus, 0.7);
    const hi = shade(c.cactus, 1.1);
    b.add(CYL8, { x, y, z, sx: 0.09 * s, sy: s, sz: 0.09 * s, yaw }, lo, hi);
    b.add(ICO, { x, y: y + s, z, sx: 0.09 * s, sy: 0.06 * s, sz: 0.09 * s }, hi);
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    for (const [side, at, top] of [[-1, 0.36, 0.72], [1, 0.5, 0.84]]) {
      const len = 0.24 * s;
      b.add(CYL6, { x, y: y + at * s, z, sx: 0.065 * s, sy: len, sz: 0.065 * s, yaw, roll: -side * Math.PI / 2 }, lo, hi);
      const ax = x + side * len * cy;
      const az = z - side * len * sy;
      b.add(CYL6, { x: ax, y: y + at * s, z: az, sx: 0.065 * s, sy: (top - at) * s, sz: 0.065 * s, yaw }, lo, hi);
      b.add(ICO, { x: ax, y: y + top * s, z: az, sx: 0.065 * s, sy: 0.04 * s, sz: 0.065 * s }, hi);
    }
    return 0.25 * s;
  },
  spire(b, x, y, z, s, yaw, c) {
    b.add(SPIRE, { x, y: y - 0.05 * s, z, sx: 0.32 * s, sy: s, sz: 0.3 * s, yaw }, shade(c.spire, 0.7), shade(c.spire, 1.1));
    b.add(CYL8, { x, y: y + 0.3 * s, z, sx: 0.3 * s, sy: 0.035 * s, sz: 0.28 * s, yaw }, c.rock);
    b.add(CYL8, { x, y: y + 0.62 * s, z, sx: 0.25 * s, sy: 0.035 * s, sz: 0.23 * s, yaw }, c.rock);
    b.add(CYL8, { x, y: y + 0.93 * s, z, sx: 0.24 * s, sy: 0.06 * s, sz: 0.22 * s, yaw }, shade(c.spire, 1.15));
    return 0.36 * s;
  },
  deadbush(b, x, y, z, s, yaw, c) {
    for (let k = 0; k < 6; k++) {
      b.add(CYL4, { x, y, z, sx: 0.025 * s, sy: (0.55 + (k % 3) * 0.12) * s, sz: 0.025 * s,
        pitch: 0.45 + (k % 2) * 0.35, yaw: yaw + k * 1.05 }, shade(c.trunk, 0.8), c.trunk);
    }
    return 0.25 * s;
  },
  snowbank(b, x, y, z, s, yaw, c, h) {
    b.add(ROCKS[h % 4], { x, y: y - 0.05 * s, z, sx: 0.55 * s, sy: 0.28 * s, sz: 0.42 * s, yaw }, c.snowShade, c.snow);
    return 0;
  },
  log(b, x, y, z, s, yaw, c) {
    const r = 0.1 * s;
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    const half = 0.48 * s;
    // A cylinder lying along the local x axis.
    b.add(CYL8, { x: x - half * cy, y: y + r, z: z + half * sy, sx: r, sy: 2 * half, sz: r, yaw, roll: -Math.PI / 2 },
      shade(c.log, 0.75), c.log);
    b.add(CYL8, { x: x + half * cy, y: y + r, z: z - half * sy, sx: r * 0.98, sy: 0.02, sz: r * 0.98, yaw, roll: -Math.PI / 2 },
      c.logEnd);
    return 0.5 * s;
  },
  // ---- Towns (Dec 2026). Buildings are turned square to the road (their
  // local x across it, z along it); `s` is their height or size. They cast
  // no blob shadow: they stand beyond the flat field.

  /// Tech city: a glass tower `s` m tall with floor bands, a crown and,
  /// on some, an antenna or a neon stripe up one corner.
  tower(b, x, y, z, s, yaw, c, h) {
    const w = 8 + bits(h, 3) * 6;
    const d = 8 + bits(h, 7) * 6;
    block(b, x, y, z, w, d, s, yaw, shade(c.glass, 0.75), c.glassTop);
    for (let at = 4; at < s - 1; at += 4) {
      b.add(BOX, { x, y: y + at, z, sx: w + 0.12, sy: 0.3, sz: d + 0.12, yaw }, c.steel);
    }
    block(b, x, y + s, z, w * 0.6, d * 0.6, 3, yaw, c.concrete);
    if (h % 3 === 0) {
      b.add(CYL4, { x, y: y + s + 3, z, sx: 0.15, sy: 7, sz: 0.15, yaw }, c.steel);
      b.add(BOX, { x, y: y + s + 10, z, sx: 0.5, sy: 0.5, sz: 0.5, yaw }, c.neon2);
    }
    if (h % 2 === 0) {
      const [px, pz] = turned(x, z, yaw, -w / 2, d / 2);
      b.add(BOX, { x: px, y: y + s * 0.45, z: pz, sx: 0.5, sy: s * 0.8, sz: 0.5, yaw }, h % 4 ? c.neon1 : c.neon2);
    }
    return 0;
  },
  /// Tech city: a wide concrete office block with window bands and roof units.
  office(b, x, y, z, s, yaw, c, h) {
    const w = 12 + bits(h, 3) * 6;
    const d = 14 + bits(h, 9) * 8;
    block(b, x, y, z, w, d, s, yaw, shade(c.concrete, 0.8), c.concrete);
    for (let at = 2.2; at < s - 1; at += 3.5) {
      b.add(BOX, { x, y: y + at, z, sx: w + 0.12, sy: 1.5, sz: d + 0.12, yaw }, shade(c.glass, 0.9));
    }
    for (const [ox, oz] of [[-2, -3], [2.5, 2]]) {
      const [px, pz] = turned(x, z, yaw, ox, oz);
      b.add(BOX, { x: px, y: y + s + 0.7, z: pz, sx: 2.4, sy: 1.4, sz: 2, yaw }, c.steel);
    }
    return 0;
  },
  /// Tech city: a double street lamp (an arm each way along the kerb).
  lamp(b, x, y, z, s, yaw, c) {
    b.add(CYL6, { x, y, z, sx: 0.1, sy: 6, sz: 0.1, yaw }, shade(c.steel, 0.8), c.steel);
    b.add(BOX, { x, y: y + 6, z, sx: 0.12, sy: 0.12, sz: 2.6, yaw }, c.steel);
    for (const oz of [-1.3, 1.3]) {
      const [px, pz] = turned(x, z, yaw, 0, oz);
      b.add(BOX, { x: px, y: y + 5.85, z: pz, sx: 0.4, sy: 0.18, sz: 0.7, yaw }, c.lamp);
    }
    return 0;
  },
  /// Tech city: a slim pylon with glowing panels.
  pylon(b, x, y, z, s, yaw, c, h) {
    b.add(BOX, { x, y: y + 2, z, sx: 0.4, sy: 4, sz: 0.4, yaw }, c.steel);
    b.add(BOX, { x, y: y + 3.6, z, sx: 0.25, sy: 1.8, sz: 0.9, yaw }, h % 2 ? c.neon1 : c.neon2);
    b.add(BOX, { x, y: y + 2.2, z, sx: 0.22, sy: 0.6, sz: 0.7, yaw }, h % 2 ? c.neon2 : c.neon1);
    return 0;
  },
  /// Old city: a townhouse `s` m tall in one of three plaster colours, with
  /// rows of windows, a tiled roof and a chimney.
  townhouse(b, x, y, z, s, yaw, c, h) {
    const w = 7 + bits(h, 3) * 3; // across the road
    const d = 6 + bits(h, 7) * 2.5; // along it (lots are 9-10 m)
    const wall = [c.plaster, c.plaster2, c.plaster3][h % 3];
    block(b, x, y, z, w, d, s, yaw, shade(wall, 0.85), wall);
    const panes = d > 7.5 ? 3 : 2;
    for (let at = 1.6; at < s - 1.5; at += 3) windows(b, x, y, z, w, d, at, panes, yaw, [0.05, 0.05, 0.07], 1.3);
    b.add(PRISM, { x, y: y + s, z, sx: w + 0.5, sy: w * 0.42, sz: d + 0.3, yaw }, shade(c.roofTile, 0.8), c.roofTile);
    const [px, pz] = turned(x, z, yaw, w * 0.2, d * 0.3);
    b.add(BOX, { x: px, y: y + s + w * 0.35, z: pz, sx: 0.6, sy: 1.6, sz: 0.6, yaw }, c.stone);
    return 0;
  },
  /// Old city: a stone bell tower with open arches and a pyramid roof
  /// (tiled or green copper).
  belltower(b, x, y, z, s, yaw, c, h) {
    const w = 5;
    block(b, x, y, z, w, w, s, yaw, shade(c.stone, 0.75), c.stone);
    for (const [sx, sz] of [[w + 0.2, 1.4], [1.4, w + 0.2]]) {
      b.add(BOX, { x, y: y + s - 2.4, z, sx, sy: 2.6, sz, yaw }, [0.04, 0.04, 0.05]);
    }
    b.add(BOX, { x, y: y + s + 0.2, z, sx: w + 0.6, sy: 0.4, sz: w + 0.6, yaw }, shade(c.stone, 1.1));
    const roof = h % 2 ? c.copper : c.roofTile;
    b.add(CONE4, { x, y: y + s + 0.4, z, sx: w * 0.78, sy: 7, sz: w * 0.78, yaw: yaw + Math.PI / 4 }, shade(roof, 0.8), roof);
    return 0;
  },
  /// Old city: 14 m of city wall with battlements, now and then a round tower.
  wall(b, x, y, z, s, yaw, c, h) {
    const len = 14.2;
    block(b, x, y, z, 2, len, 6, yaw, shade(c.stone, 0.7), c.stone);
    for (let k = 0; k < 7; k++) {
      const [px, pz] = turned(x, z, yaw, 0, (k + 0.5) / 7 * len - len / 2);
      b.add(BOX, { x: px, y: y + 6.5, z: pz, sx: 2, sy: 1, sz: 1, yaw }, c.stone);
    }
    if (h % 4 === 0) {
      b.add(CYL10, { x, y: y - SINK, z, sx: 3, sy: 11 + SINK, sz: 3, yaw }, shade(c.stone, 0.7), c.stone);
      b.add(CONE10, { x, y: y + 11, z, sx: 3.4, sy: 4.5, sz: 3.4, yaw }, shade(c.roofTile, 0.8), c.roofTile);
    }
    return 0;
  },
  /// Old city: an iron lantern post.
  lantern(b, x, y, z, s, yaw, c) {
    b.add(CYL6, { x, y, z, sx: 0.08, sy: 3.2, sz: 0.08, yaw }, [0.05, 0.05, 0.05]);
    b.add(BOX, { x, y: y + 3.4, z, sx: 0.4, sy: 0.5, sz: 0.4, yaw }, c.lamp);
    b.add(CONE4, { x, y: y + 3.65, z, sx: 0.35, sy: 0.3, sz: 0.35, yaw: yaw + Math.PI / 4 }, [0.05, 0.05, 0.05]);
    return 0;
  },
  /// Village: a whitewashed or timber cottage `s` m wide with a thatched
  /// roof, a door and a chimney.
  cottage(b, x, y, z, s, yaw, c, h) {
    const w = s;
    const d = s * 1.3;
    const wall = h % 3 ? c.plaster : shade(c.timber, 1.4);
    block(b, x, y, z, w, d, s * 0.5, yaw, shade(wall, 0.85), wall);
    windows(b, x, y, z, w, d, s * 0.28, 2, yaw, [0.06, 0.05, 0.05], 0.8);
    b.add(BOX, { x, y: y + 0.9, z, sx: w + 0.1, sy: 1.8, sz: 0.9, yaw }, c.timber);
    b.add(PRISM, { x, y: y + s * 0.5, z, sx: w + 0.8, sy: s * 0.55, sz: d + 0.6, yaw }, shade(c.thatch, 0.75), c.thatch);
    const [px, pz] = turned(x, z, yaw, w * 0.18, -d * 0.32);
    b.add(BOX, { x: px, y: y + s * 0.85, z: pz, sx: 0.6, sy: 1.6, sz: 0.6, yaw }, c.stone);
    return 0;
  },
  /// Village: a red barn `s` m wide with a dark roof and big doors.
  barn(b, x, y, z, s, yaw, c) {
    const d = s * 1.6;
    block(b, x, y, z, s, d, s * 0.55, yaw, shade(c.barnRed, 0.8), c.barnRed);
    b.add(PRISM, { x, y: y + s * 0.55, z, sx: s + 0.6, sy: s * 0.45, sz: d + 0.4, yaw }, shade(c.timber, 0.8), c.timber);
    b.add(BOX, { x, y: y + s * 0.2, z, sx: s + 0.1, sy: s * 0.4, sz: s * 0.4, yaw }, shade(c.timber, 0.7));
    return 0;
  },
  /// Village: a haystack.
  haystack(b, x, y, z, s, yaw, c) {
    b.add(CYL8, { x, y, z, sx: 0.5 * s, sy: 0.45 * s, sz: 0.5 * s, yaw }, shade(c.hay, 0.75), c.hay);
    b.add(CONE7, { x, y: y + 0.45 * s, z, sx: 0.52 * s, sy: 0.4 * s, sz: 0.52 * s, yaw }, c.hay, shade(c.hay, 1.1));
    return 0.55 * s;
  },
  /// Village: a stone well with a little roof.
  well(b, x, y, z, s, yaw, c) {
    b.add(CYL10, { x, y, z, sx: 0.8, sy: 0.8, sz: 0.8, yaw }, shade(c.stone, 0.8), c.stone);
    for (const ox of [-0.7, 0.7]) {
      const [px, pz] = turned(x, z, yaw, ox, 0);
      b.add(BOX, { x: px, y: y + 1.1, z: pz, sx: 0.12, sy: 2.2, sz: 0.12, yaw }, c.timber);
    }
    b.add(PRISM, { x, y: y + 2.1, z, sx: 1.9, sy: 0.7, sz: 1.4, yaw: yaw + Math.PI / 2 }, shade(c.thatch, 0.8), c.thatch);
    return 0.9;
  },
  /// Village: 6 m of wooden fence along the road.
  fence(b, x, y, z, s, yaw, c) {
    for (const oz of [-3, 0, 3]) {
      const [px, pz] = turned(x, z, yaw, 0, oz);
      b.add(BOX, { x: px, y: y + 0.55, z: pz, sx: 0.12, sy: 1.1, sz: 0.12, yaw }, shade(c.fence, 0.8), c.fence);
    }
    for (const at of [0.45, 0.9]) {
      b.add(BOX, { x, y: y + at, z, sx: 0.06, sy: 0.1, sz: 6, yaw }, c.fence);
    }
    return 0;
  },
  /// Village: a windmill `s` m tall with four sails.
  windmill(b, x, y, z, s, yaw, c, h) {
    b.add(SPIRE, { x, y: y - SINK, z, sx: 0.22 * s, sy: s * 0.8 + SINK, sz: 0.22 * s, yaw }, shade(c.plaster, 0.8), c.plaster);
    b.add(CONE7, { x, y: y + s * 0.8, z, sx: 0.16 * s, sy: 0.18 * s, sz: 0.16 * s, yaw }, shade(c.roofTile, 0.8), c.roofTile);
    const [hx, hz] = turned(x, z, yaw, -0.18 * s, 0);
    const turn = bits(h, 5) * Math.PI;
    for (let k = 0; k < 4; k++) {
      const a = turn + (k * Math.PI) / 2;
      const r = 0.24 * s;
      const [px, pz] = turned(hx, hz, yaw, 0, Math.sin(a) * r);
      b.add(BOX, { x: px, y: y + s * 0.78 + Math.cos(a) * r, z: pz, sx: 0.08, sy: 0.48 * s, sz: 0.09 * s,
        yaw, pitch: a }, c.sail);
    }
    return 0;
  },

  /// A boulder lying on the road (the obstacle): 1.4 m wide, 1 m high.
  boulder(b, x, y, z, s, yaw, c, h) {
    b.add(ROCKS[h % 4], { x, y: y + 0.45, z, sx: 0.74, sy: 0.56, sz: 0.62, yaw }, shade(c.boulder, 0.75), c.boulderLight);
    b.add(ROCKS[(h + 1) % 4], { x: x + 0.45 * Math.cos(yaw), y: y + 0.12, z: z - 0.45 * Math.sin(yaw),
      sx: 0.3, sy: 0.22, sz: 0.28, yaw: yaw + 1 }, shade(c.boulder, 0.75), c.boulder);
    return 0.95;
  },
  /// A wooden ramp on the road, its lip striped yellow and black (yaw = the
  /// road's, so it rises toward riders' direction of travel).
  ramp(b, x, y, z, s, yaw) {
    const { length, width, height } = RAMP;
    b.add(WEDGE, { x, y, z, sx: width, sy: height, sz: length, yaw }, [0.3, 0.15, 0.06], [0.62, 0.38, 0.16]);
    // Planks: darker slats across the slope.
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    for (let k = 1; k < 4; k++) {
      const u = k / 4; // 0 back … 1 lip
      const along = (0.5 - u) * length; // local z
      b.add(BOX, { x: x + along * sy, y: y + u * height + 0.02, z: z + along * cy, sx: width * 0.98, sy: 0.04,
        sz: 0.08, yaw, pitch: Math.atan2(height, length) }, [0.22, 0.11, 0.04]);
    }
    // Stripes along the lip.
    for (let k = 0; k < 6; k++) {
      const off = (k - 2.5) * (width / 6);
      const along = -0.5 * length;
      b.add(BOX, { x: x + off * cy + along * sy, y: y + height - 0.06, z: z - off * sy + along * cy,
        sx: width / 6, sy: 0.14, sz: 0.06, yaw }, k % 2 ? [0.02, 0.02, 0.02] : [0.9, 0.62, 0.03]);
    }
    return 1.6;
  },
  /// The gate over the start and finish line of a race track: two posts and
  /// a chequered board across the road (yaw = the road's).
  gate(b, x, y, z, s, yaw) {
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    const red = [0.55, 0.06, 0.04];
    for (const side of [-1, 1]) {
      const ox = side * (GATE.width / 2);
      b.add(BOX, { x: x + ox * cy, y: y + GATE.height / 2, z: z - ox * sy, sx: 0.5, sy: GATE.height, sz: 0.5, yaw },
        red, [0.8, 0.12, 0.06]);
    }
    const size = GATE.board / GATE.rows;
    const columns = Math.round(GATE.width / size);
    const wide = GATE.width / columns;
    for (let r = 0; r < GATE.rows; r++) {
      for (let k = 0; k < columns; k++) {
        const ox = (k + 0.5) * wide - GATE.width / 2;
        b.add(BOX, { x: x + ox * cy, y: y + GATE.height + (r + 0.5) * size, z: z - ox * sy, sx: wide, sy: size,
          sz: 0.3, yaw }, (k + r) % 2 ? [0.02, 0.02, 0.02] : [0.9, 0.9, 0.88]);
      }
    }
    return 0;
  },
  /// A warning post before a cliff: a yellow diamond with a down chevron,
  /// facing riders coming up behind it (yaw = the road's).
  sign(b, x, y, z, s, yaw) {
    b.add(BOX, { x, y: y + 0.8, z, sx: 0.1, sy: 1.6, sz: 0.1, yaw }, [0.08, 0.05, 0.03], [0.1, 0.07, 0.04]);
    b.add(BOX, { x, y: y + 1.9, z, sx: 0.66, sy: 0.66, sz: 0.05, yaw, roll: Math.PI / 4 }, [0.88, 0.54, 0.03]);
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    for (const side of [-1, 1]) {
      const ox = side * 0.13;
      b.add(BOX, { x: x + ox * cy + 0.04 * sy, y: y + 1.86, z: z - ox * sy + 0.04 * cy, sx: 0.34, sy: 0.08, sz: 0.02,
        yaw, roll: side * 0.75 }, [0.02, 0.015, 0.01]);
    }
    return 0.3;
  },
};

// What grows beside the road in each region: tries per segment, chance per
// try, then [object, weight, size m, min offset m beyond the road edge, spread m].
// Towns also have `rows`: buildings standing along the street, square to
// it, one per lot on each side: [object, lot length m, offset m beyond the
// road edge (to its middle), size min m, size max m, chance a lot is built].
// Rows start beyond the field riders can reach (15 m from the centre).
export const REGION_SCENERY = [
  {
    // Steppe: open grassland, lone trees, a few tents.
    tries: 3, chance: 0.32,
    kinds: [["tuft", 36, 1.0, 1, 30], ["bush", 16, 1.8, 3, 50], ["rock", 12, 1.8, 3, 80],
      ["tree", 16, 7, 6, 110], ["tent", 6, 5, 12, 60]],
  },
  {
    // Desert: cacti close by, rock spires out on the slopes.
    tries: 3, chance: 0.28,
    kinds: [["cactus", 34, 4, 3, 50], ["deadbush", 22, 1.5, 2, 30], ["rock", 18, 2, 3, 90],
      ["spire", 16, 18, 25, 95]],
  },
  {
    // Snow: snowy pines climbing the slopes, drifts.
    tries: 4, chance: 0.42,
    kinds: [["snowpine", 60, 9, 3, 110], ["snowbank", 25, 2.6, 2, 30], ["rock", 15, 2, 3, 70]],
  },
  {
    // Forest: dense trees, fallen logs.
    tries: 5, chance: 0.7,
    kinds: [["tree", 40, 9, 3, 110], ["pine", 40, 11, 3, 110], ["bush", 12, 2.4, 2, 20],
      ["log", 8, 3.2, 2, 12]],
  },
  {
    // Tech city: double street lamps, glass towers in three rows (the back
    // one a skyline), office blocks, neon pylons and street trees.
    tries: 2, chance: 0.35,
    kinds: [["pylon", 30, 1, 2, 4], ["tree", 30, 6, 2, 5], ["bush", 40, 1.6, 1, 5]],
    rows: [["lamp", 25, 1.2, 1, 1, 1], ["tower", 24, 20, 22, 60, 0.85], ["office", 30, 42, 10, 22, 0.8],
      ["tower", 36, 72, 34, 95, 0.75]],
  },
  {
    // Old city: lanterns, two rows of townhouses, bell towers, the old wall.
    tries: 2, chance: 0.3,
    kinds: [["bush", 40, 1.6, 1, 5], ["tree", 25, 6, 2, 6], ["rock", 15, 1.2, 1, 4]],
    rows: [["lantern", 20, 1.2, 1, 1, 1], ["townhouse", 9, 14, 8, 14, 0.92], ["townhouse", 10, 27, 9, 16, 0.85],
      ["belltower", 130, 46, 20, 32, 0.6], ["wall", 14, 76, 1, 1, 0.95]],
  },
  {
    // Villages: fences along the road, cottages and barns, haystacks, wells,
    // windmills on the hills, orchards and meadows.
    tries: 3, chance: 0.35,
    kinds: [["tuft", 40, 1.0, 1, 30], ["tree", 22, 7, 8, 100], ["bush", 16, 1.8, 3, 40],
      ["haystack", 12, 3, 10, 50], ["well", 3, 1, 9, 20], ["windmill", 2, 12, 45, 60]],
    rows: [["fence", 6, 2.5, 1, 1, 0.55], ["cottage", 22, 17, 5, 7, 0.55], ["barn", 70, 40, 9, 12, 0.5]],
  },
];
