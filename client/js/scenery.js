// Low-poly roadside objects, merged into one mesh per road chunk. Shapes are
// flat-shaded triangles with vertex colours (linear 0-1), built once when a
// chunk is first needed. Everything here is decoration: none of it touches
// the game rules.

import { hash } from "./track.js";
import { geoData, toGeometry } from "./geodata.js";
import { WIND_WAY } from "./nature.js";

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

/// Cylinder: radius 1 at y = 0, `top` at y = 1, with a top cap unless
/// something stands on it (`cap`).
function cylinder(seg, top = 1, cap = true) {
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
    if (cap) out.push(0, 1, 0, c1 * top, 1, s1 * top, c0 * top, 1, s0 * top);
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

/// A lump of leaves, radius about 1 around the origin: an icosahedron with
/// every face in four, dented (`jitter`) corner by corner.
function lump(jitter, salt) {
  const { tris } = ico();
  const out = [];
  const corner = (p) => {
    const len = Math.hypot(...p);
    const u = p.map((c) => c / len);
    const h = hash(Math.round(u[0] * 50) * 7919 + Math.round(u[1] * 50) * 104729 + Math.round(u[2] * 50) * 31 + salt);
    const k = 1 - jitter / 2 + (jitter * (h % 1000)) / 1000;
    return u.map((c) => c * k);
  };
  for (let t = 0; t < tris.length; t += 9) {
    const [a, b, c] = [0, 3, 6].map((o) => tris.slice(t + o, t + o + 3));
    const mid = (p, q) => p.map((v, i) => (v + q[i]) / 2);
    const [ab, bc, ca] = [mid(a, b), mid(b, c), mid(c, a)];
    for (const f of [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]) for (const p of f) out.push(...corner(p));
  }
  return { tris: out, y0: -1, y1: 1 };
}

/// A tier of a fir close up: a cone whose edge hangs in `n` points.
function skirt(n) {
  const out = [];
  const rim = (j) => {
    const a = (j / (2 * n)) * Math.PI * 2;
    const r = j % 2 ? 0.76 : 1.06;
    return [Math.cos(a) * r, j % 2 ? 0.1 : -0.05, Math.sin(a) * r];
  };
  for (let j = 0; j < 2 * n; j++) out.push(...rim(j), 0, 1, 0, ...rim(j + 1));
  return { tris: out, y0: 0, y1: 1 };
}

/// Octahedron of radius 1 around the origin.
function octa() {
  const out = [];
  const ring = [[1, 0, 0], [0, 0, 1], [-1, 0, 0], [0, 0, -1]];
  ring.forEach((a, i) => {
    const b = ring[(i + 1) % 4];
    out.push(...a, 0, 1, 0, ...b, ...b, 0, -1, 0, ...a);
  });
  return { tris: out, y0: -1, y1: 1 };
}

/// Box centred on the origin, 1 m each way, with only the `faces` that can
/// be seen (M39 B): "x" its side at x = -0.5, "X" the one at +0.5, "y" its
/// bottom, "Y" its top, "z" and "Z" its ends (riders coming see "Z").
function box(faces) {
  const out = [];
  const q = (a, b, c, d) => out.push(...a, ...b, ...c, ...a, ...c, ...d);
  const p = (x, y, z) => [x - 0.5, y - 0.5, z - 0.5];
  if (faces.includes("Z")) q(p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1));
  if (faces.includes("z")) q(p(1, 0, 0), p(0, 0, 0), p(0, 1, 0), p(1, 1, 0));
  if (faces.includes("x")) q(p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0));
  if (faces.includes("X")) q(p(1, 0, 1), p(1, 0, 0), p(1, 1, 0), p(1, 1, 1));
  if (faces.includes("Y")) q(p(0, 1, 1), p(1, 1, 1), p(1, 1, 0), p(0, 1, 0));
  if (faces.includes("y")) q(p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1));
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

/// A roof as `prism`, its slopes in `n` courses (of tiles, of thatch), each
/// one's lower edge `lip` proud of the one below.
function courses(n, lip) {
  const out = [];
  const q = (a, b, c, d) => out.push(...a, ...b, ...c, ...a, ...c, ...d);
  for (const side of [-1, 1]) {
    for (let k = 0; k < n; k++) {
      const [x0, x1] = [side * 0.5 * (1 - k / n), side * 0.5 * (1 - (k + 1) / n)];
      const [y0, y1] = [k / n, (k + 1) / n];
      q([x0, y0 + lip, -0.5], [x0, y0 + lip, 0.5], [x1, y1, 0.5], [x1, y1, -0.5]);
      q([x0, y0, -0.5], [x0, y0, 0.5], [x0, y0 + lip, 0.5], [x0, y0 + lip, -0.5]);
    }
  }
  for (const z of [-0.5, 0.5]) out.push(-0.5, 0, z, 0.5, 0, z, 0, 1, z);
  return { tris: out, y0: 0, y1: 1 };
}

/// A grass blade: one triangle, base 1 wide at y = 0, tip at y = 1.
function blade() {
  return { tris: [-0.5, 0, 0, 0.5, 0, 0, 0.15, 1, 0], y0: 0, y1: 1 };
}

const CONE4 = cone(4);
const CONE5 = cone(5);
const CONE7 = cone(7);
const CONE10 = cone(10);
const CYL4 = cylinder(4);
const CYL6 = cylinder(6);
const CYL8 = cylinder(8);
const CYL10 = cylinder(10);
// Without a top: something stands on it, or it is too thin or high to see.
const STEM3 = cylinder(3, 1, false);
const STEM4 = cylinder(4, 1, false);
const STEM5 = cylinder(5, 1, false);
const STEM6 = cylinder(6, 1, false);
const STEM7 = cylinder(7, 1, false);
const STEM8 = cylinder(8, 1, false);
const STEM10 = cylinder(10, 1, false);
const SPIRE = cylinder(7, 0.6, false);
const ICO = ico();
const OCTA = octa();
const ROCKS = [ico(0.45, 1), ico(0.45, 2), ico(0.45, 3), ico(0.45, 4)];
const LEAVES = [ico(0.3, 11), ico(0.3, 12)];
const CROWN = lump(0.24, 13);
const SKIRT = skirt(7);
export const BOX = box("xXyYzZ");
const STANDING = box("xXYzZ"); // on the ground, or on something
const WALLS = box("xXzZ"); // under a roof
const BAND = box("xXyzZ"); // round a building, above eye level
const PANE = box("xXZ"); // through a building, poking out at its sides
const SIDES = box("xX");
const RAIL = box("xXyY"); // its ends in posts
const SLAT = box("X"); // one face, seen from both sides
const FRONT = box("Z");
const BLADE = blade();
const WEDGE = wedge();
const PRISM = prism();
const TILES = courses(6, 0.03);
const THATCH = courses(3, 0.07);
/// The parts of a windmill's sails (life.js).
export const SAIL_SPAR = BOX;
export const SAIL_CLOTH = SLAT;

// ---- Builder -------------------------------------------------------------------

// How far each kind of plant sways in the wind at its top (M24 B): m per m
// of its size, and how high its top is (share of its size). Anything not
// here stands still: buildings, posts, boards, rocks, cacti.
export const FLEX = {
  tree: [0.025, 1], pine: [0.02, 1], snowpine: [0.015, 1], bush: [0.06, 0.5], tuft: [0.12, 1],
  deadbush: [0.05, 0.7],
};

// Which of an object's two shapes triangles belong to (MeshBuilder.runs).
const NEAR = 0;
const BOTH = 1;
const FAR = 2;

/// Collects transformed, coloured triangles into one BufferGeometry, with
/// how far each vertex sways in the wind, or below 0 how strongly it shines
/// by itself (nature.js `swaying`).
///
/// Things can have two shapes (M39 B): the one seen close up and a simpler
/// one drawn far off (chunks.js picks). Both lie in the same buffers, with
/// what they share stored once: first what only the near shape has, then what
/// both have, then what only the far one has, so each is one stretch of it
/// (`near` and `far`: geodata.js).
export class MeshBuilder {
  constructor() {
    this.size = 0; // numbers in each of pos, nor, col (sway has one a vertex)
    this.pos = new Float32Array(4096);
    this.nor = new Float32Array(4096);
    this.col = new Float32Array(4096);
    this.sway = new Float32Array(Math.ceil(4096 / 3));
    this.runs = [{ of: BOTH, from: 0 }]; // which shape it is for, from which number on
    this.notes = []; // what moves by itself (`note`)
    this.bend(0);
  }

  /// Notes something here that moves by itself (life.js): { kind: "sails" |
  /// "flags" | "smoke", x, y, z, yaw, size (m), color }.
  note(what) {
    this.notes.push(what);
  }

  /// Adds something in two shapes: `make(false)` the one seen close up,
  /// `make(true)` the simpler one drawn far off (it may add nothing). What is
  /// added outside of this belongs to both.
  twoShapes(make) {
    this.runs.push({ of: NEAR, from: this.size });
    make(false);
    this.runs.push({ of: FAR, from: this.size });
    make(true);
    this.runs.push({ of: BOTH, from: this.size });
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
  /// `color` at the shape's bottom to `top` at its top. With `shine` it
  /// shines by itself, that many times its colour (nature.js `swaying`).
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
    const shine = t.shine ?? 0;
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
        sway[n / 3] = shine ? -shine : flex * up * up;
      }
    }
    this.size = n;
  }

  get empty() {
    return this.size === 0;
  }

  /// What was built, as plain arrays (geodata.js), the near shapes' own
  /// first and the far ones' last.
  arrays() {
    const n = this.size;
    const ends = this.runs.map((_, i) => this.runs[i + 1]?.from ?? n);
    const count = [0, 0, 0]; // numbers of NEAR, BOTH and FAR
    this.runs.forEach(({ of, from }, i) => (count[of] += ends[i] - from));
    const sorted = (source, each) => {
      const out = new Float32Array(n / each);
      const at = [0, count[NEAR] / each, (count[NEAR] + count[BOTH]) / each];
      this.runs.forEach(({ of, from }, i) => {
        out.set(source.subarray(from / each, ends[i] / each), at[of]);
        at[of] += (ends[i] - from) / each;
      });
      return out;
    };
    const data = geoData({
      position: [sorted(this.pos, 1), 3], normal: [sorted(this.nor, 1), 3], color: [sorted(this.col, 1), 3],
      sway: [sorted(this.sway, 3), 1],
    });
    data.near = [0, (count[NEAR] + count[BOTH]) / 3];
    data.far = [count[NEAR] / 3, (count[BOTH] + count[FAR]) / 3];
    return data;
  }

  geometry() {
    return toGeometry(this.arrays());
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

  /// What was built, as plain arrays (geodata.js).
  arrays() {
    return geoData({ position: [this.pos, 3], uv: [this.uv, 2] });
  }

  geometry() {
    return toGeometry(this.arrays());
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

// Trees and roofs up to this far beyond the road's edge (m) are finer close up (M39 E).
const FINE_TO = 35;

const FLAG_COLORS = [[0.6, 0.04, 0.03], [0.03, 0.12, 0.5], [0.75, 0.42, 0.03], [0.8, 0.77, 0.68]]; // linear
const FLAG_YAW = -Math.atan2(WIND_WAY[1], WIND_WAY[0]); // they fly the way the wind blows

/// A flag `size` m long on a pole of `pole` m standing at (x, y, z), its
/// colour by the hash `h`.
function flag(b, x, y, z, pole, size, h) {
  b.add(STEM3, { x, y, z, sx: 0.035, sy: pole, sz: 0.035 }, [0.12, 0.09, 0.06]);
  b.note({ kind: "flags", x, y: y + pole - 0.33 * size, z, yaw: FLAG_YAW, size, color: FLAG_COLORS[h % FLAG_COLORS.length] });
}

/// How far buildings reach below the ground, so slopes never show a gap.
const SINK = 2;

/// A block w × d, `top` m tall, from `color` at the foot to `topColor`,
/// flat-roofed (else `shape` WALLS, for a roof to stand on).
function block(b, x, y, z, w, d, top, yaw, color, topColor = color, shape = STANDING) {
  b.add(shape, { x, y: y + (top - SINK) / 2, z, sx: w, sy: top + SINK, sz: d, yaw }, color, topColor);
}

/// What shines by itself (M39 C), times its colour in fair weather: street
/// lamps, lanterns and neon; windows with somebody home, one in WINDOWS_LIT,
/// their light WINDOW_LIGHT of the palette's; in the tech city whole floors
/// of a tower (one in TOWER_LIT) and an office block (one in OFFICE_LIT).
const LAMP_SHINE = 0.9;
const NEON_SHINE = 0.9;
const WINDOW_SHINE = 1.6;
const WINDOW_LIGHT = 0.35;
const WINDOWS_LIT = 5;
const TOWER_LIT = 6;
const OFFICE_LIT = 4;

/// Is one in `n` of a building's (hash `h`) windows or floors lit: this one?
function isLit(h, at, n) {
  return hash(h + Math.round(at * 10) * 31) % n === 0;
}

const lightOf = (c) => 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];

/// A row of windows in a block's long sides, `n` panes each, at height `at`,
/// some of them lit (`light`; `h`: the building's hash). Far off they run
/// together into one band, as dark and as lit as panes and `wall` are together.
function windows(b, x, y, z, w, d, at, n, yaw, h, { dark, light, wall, pane = 1.2 }) {
  const wide = Math.min(1, d / n * 0.5);
  const panes = Array.from({ length: n }, (_, k) => isLit(h, at + k, WINDOWS_LIT));
  b.twoShapes((far) => {
    if (far) {
      const share = wide / d; // of the wall, a pane
      const lit = panes.filter(Boolean).length * share;
      const band = wall.map((c, i) => c * (1 - n * share) + dark[i] * (n * share - lit) + light[i] * lit);
      b.add(SIDES, { x, y: y + at, z, sx: w + 0.12, sy: pane, sz: d, yaw,
        shine: (WINDOW_SHINE * lit * lightOf(light)) / lightOf(band) }, band);
      return;
    }
    panes.forEach((lit, k) => {
      const [px, pz] = turned(x, z, yaw, 0, ((k + 0.5) / n - 0.5) * d);
      b.add(PANE, { x: px, y: y + at, z: pz, sx: w + 0.12, sy: pane, sz: wide, yaw, shine: lit ? WINDOW_SHINE : 0 },
        lit ? light : dark);
    });
  });
}

// The simpler shapes for far off have fewer corners, so they are made this
// much wider to cover as much of the picture as the full ones.
const OCTA_WIDER = 1.16; // than an ICO
const CONE5_WIDER = 1.04; // than a CONE7
const STEM5_WIDER = 1.1; // than a STEM8

/// A pine's three tiers: where each starts, its radius and its height
/// (shares of the tree's).
const PINE_TIERS = [[0.16, 0.34, 0.46], [0.38, 0.27, 0.4], [0.58, 0.19, 0.42]];

/// Each object: (builder, x, y, z on the ground, size m, yaw, palette
/// (linear colours), h (a hash for variation), far (m from the road)).
/// Returns the radius of its shadow (0 for none). What has a simpler shape
/// for far off (MeshBuilder.twoShapes) keeps its outline and colours there:
/// where they take over a metre is a few pixels (graphics.js simplerFrom).
export const OBJECTS = {
  pine(b, x, y, z, s, yaw, c, h, out) {
    const tier = out > FINE_TO ? CONE7 : SKIRT;
    b.twoShapes((far) => {
      b.add(far ? STEM3 : STEM6, { x, y, z, sx: 0.05 * s, sy: 0.3 * s, sz: 0.05 * s, yaw }, shade(c.trunk, 0.8), c.trunk);
      for (const [y0, r, h] of PINE_TIERS) {
        const wide = r * s * (far ? CONE5_WIDER : 1);
        b.add(far ? CONE5 : tier, { x, y: y + y0 * s, z, sx: wide, sy: h * s, sz: wide, yaw: yaw + y0 * 5 },
          shade(c.pine, 0.6), shade(c.pine, 1.15));
      }
    });
    return 0.32 * s;
  },
  snowpine(b, x, y, z, s, yaw, c, h, out) {
    b.twoShapes((far) => {
      const tier = far ? CONE5 : out > FINE_TO ? CONE7 : SKIRT;
      b.add(far ? STEM3 : STEM6, { x, y, z, sx: 0.05 * s, sy: 0.3 * s, sz: 0.05 * s, yaw }, shade(c.trunk, 0.8), c.trunk);
      for (const [y0, r, h] of PINE_TIERS) {
        const wide = r * s * (far ? CONE5_WIDER : 1);
        b.add(tier, { x, y: y + y0 * s, z, sx: wide, sy: h * s, sz: wide, yaw: yaw + y0 * 5 },
          shade(c.pine, 0.6), c.pine);
        // Snow lying on the upper half of each tier.
        b.add(tier, { x, y: y + (y0 + h * 0.48) * s, z, sx: wide * 0.54, sy: h * 0.54 * s, sz: wide * 0.54,
          yaw: yaw + y0 * 5 }, c.snowShade, c.snow);
      }
    });
    return 0.32 * s;
  },
  tree(b, x, y, z, s, yaw, c, h, out) {
    const tint = 0.9 + (h % 20) / 100;
    const low = shade(c.leaf, 0.62 * tint);
    const high = shade(c.leaf, 1.15 * tint);
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    b.twoShapes((far) => {
      b.add(far ? STEM3 : STEM6, { x, y, z, sx: 0.06 * s, sy: 0.55 * s, sz: 0.06 * s, yaw }, shade(c.trunk, 0.7), c.trunk);
      if (out > 40) return; // one crown, below
      if (!far && !(out > FINE_TO)) {
        // Close to the road: a dented crown with lumps of leaves round it.
        for (const [ox, oy, oz, r, shape] of [[0, 0.69, 0, 0.27, CROWN], [0.19, 0.57, 0.06, 0.2, LEAVES[0]],
          [-0.17, 0.59, -0.07, 0.21, LEAVES[1]], [0.05, 0.54, -0.13, 0.17, LEAVES[1]], [-0.05, 0.56, 0.13, 0.17, LEAVES[0]],
          [0.08, 0.85, -0.05, 0.15, LEAVES[0]]]) {
          b.add(shape, { x: x + (ox * cy + oz * sy) * s, y: y + oy * s, z: z + (-ox * sy + oz * cy) * s,
            sx: r * s, sy: r * 0.9 * s, sz: r * s, yaw: yaw + ox * 9 + oz * 5 }, low, high);
        }
        return;
      }
      for (const [ox, oy, oz, r] of [[0, 0.7, 0, 0.29], [0.18, 0.56, 0.06, 0.21], [-0.16, 0.58, -0.07, 0.22]]) {
        const simple = far && ox !== 0; // the top one stays round: its outline shows most
        const wider = simple ? OCTA_WIDER : 1;
        b.add(simple ? OCTA : ICO, { x: x + (ox * cy + oz * sy) * s, y: y + oy * s, z: z + (-ox * sy + oz * cy) * s,
          sx: r * wider * s, sy: r * wider * 0.9 * s, sz: r * wider * s, yaw: yaw + ox * 9 }, low, high);
      }
    });
    if (out > 40) b.add(ICO, { x, y: y + 0.66 * s, z, sx: 0.33 * s, sy: 0.3 * s, sz: 0.33 * s, yaw }, low, high);
    return 0.34 * s;
  },
  bush(b, x, y, z, s, yaw, c) {
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    b.twoShapes((far) => {
      const wider = far ? OCTA_WIDER : 1;
      for (const [ox, oz, r] of [[-0.18, 0, 0.3], [0.2, 0.05, 0.33], [0, -0.15, 0.26]]) {
        b.add(far ? OCTA : ICO, { x: x + (ox * cy + oz * sy) * s, y: y + r * 0.6 * s, z: z + (-ox * sy + oz * cy) * s,
          sx: r * wider * s, sy: r * wider * 0.8 * s, sz: r * wider * s, yaw: yaw + ox * 7 },
        shade(c.bush, 0.65), shade(c.bush, 1.1));
      }
    });
    return 0.4 * s;
  },
  rock(b, x, y, z, s, yaw, c, h) {
    b.add(ROCKS[h % 4], { x, y: y + 0.12 * s, z, sx: 0.55 * s, sy: 0.38 * s, sz: 0.48 * s, yaw },
      shade(c.rock, 0.7), shade(c.rock, 1.12));
    return 0.5 * s;
  },
  post(b, x, y, z, s, yaw, c) {
    b.twoShapes((far) => {
      b.add(far ? FRONT : STANDING, { x, y: y + 0.5 * s, z, sx: 0.12, sy: s, sz: 0.12, yaw }, shade(c.post, 0.85), c.post);
      b.add(far ? FRONT : WALLS, { x, y: y + 0.9 * s, z, sx: 0.13, sy: 0.18, sz: 0.13, yaw }, c.postTop);
    });
    return 0;
  },
  tuft(b, x, y, z, s, yaw, c, h) {
    // Far off two wide blades stand for the five.
    b.twoShapes((far) => {
      for (let k = 0; k < (far ? 2 : 5); k++) {
        const hk = hash(h + k * 31);
        b.add(BLADE, { x: x + ((hk % 100) / 100 - 0.5) * 0.4 * s, y, z: z + (((hk >>> 8) % 100) / 100 - 0.5) * 0.4 * s,
          sx: (far ? 0.32 : 0.14) * s, sy: (0.55 + ((hk >>> 16) % 50) / 100) * s, sz: 1, yaw: yaw + k * 1.3 },
        shade(c.tuft, 0.6), shade(c.tuft, 1.1));
      }
    });
    return 0;
  },
  tent(b, x, y, z, s, yaw, c, h) {
    // Somebody home: smoke from the middle; else a pennant.
    if ((h >>> 6) % 2) b.note({ kind: "smoke", x, y: y + 0.88 * s, z, size: 1.1 });
    else flag(b, x, y + 0.86 * s, z, 1.1, 1, h >>> 7);
    b.twoShapes((far) => {
      const [side, roof] = far ? [STEM7, CONE7] : [STEM10, CONE10];
      b.add(side, { x, y, z, sx: 0.5 * s, sy: 0.42 * s, sz: 0.5 * s, yaw }, shade(c.tent, 0.8), c.tent);
      b.add(roof, { x, y: y + 0.4 * s, z, sx: 0.56 * s, sy: 0.42 * s, sz: 0.56 * s, yaw }, c.tent, shade(c.tent, 1.08));
      b.add(side, { x, y: y + 0.36 * s, z, sx: 0.505 * s, sy: 0.06 * s, sz: 0.505 * s, yaw }, c.tentTrim);
      if (!far) b.add(CYL6, { x, y: y + 0.8 * s, z, sx: 0.05 * s, sy: 0.08 * s, sz: 0.05 * s, yaw }, c.tentTrim);
    });
    // Door.
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    b.add(STANDING, { x: x + 0.5 * s * sy, y: y + 0.16 * s, z: z + 0.5 * s * cy, sx: 0.2 * s, sy: 0.32 * s, sz: 0.04 * s, yaw },
      shade(c.tentTrim, 0.8));
    return 0.6 * s;
  },
  cactus(b, x, y, z, s, yaw, c) {
    const lo = shade(c.cactus, 0.7);
    const hi = shade(c.cactus, 1.1);
    const cy = Math.cos(yaw);
    const sy = Math.sin(yaw);
    // Round tips close up; far off everything ends as high without them.
    b.twoShapes((far) => {
      const [stem, arm, tip] = far ? [STEM5, STEM3, 0.05] : [CYL8, CYL6, 0];
      b.add(stem, { x, y, z, sx: 0.09 * s, sy: (1 + tip) * s, sz: 0.09 * s, yaw }, lo, hi);
      if (!far) b.add(ICO, { x, y: y + s, z, sx: 0.09 * s, sy: 0.06 * s, sz: 0.09 * s }, hi);
      for (const [side, at, top] of [[-1, 0.36, 0.72], [1, 0.5, 0.84]]) {
        const len = 0.24 * s;
        b.add(arm, { x, y: y + at * s, z, sx: 0.065 * s, sy: len, sz: 0.065 * s, yaw, roll: -side * Math.PI / 2 }, lo, hi);
        const ax = x + side * len * cy;
        const az = z - side * len * sy;
        b.add(arm, { x: ax, y: y + at * s, z: az, sx: 0.065 * s, sy: (top - at + tip / 2) * s, sz: 0.065 * s, yaw }, lo, hi);
        if (!far) b.add(ICO, { x: ax, y: y + top * s, z: az, sx: 0.065 * s, sy: 0.04 * s, sz: 0.065 * s }, hi);
      }
    });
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
    // Twigs; far off thinner than a pixel, so three wide blades for all of
    // them, where the ones leaning out most are.
    b.twoShapes((far) => {
      for (let k = far ? 1 : 0; k < 6; k += far ? 2 : 1) {
        const twig = { x, y, z, sx: 0.025 * s, sy: (0.55 + (k % 3) * 0.12) * s, sz: 0.025 * s,
          pitch: 0.45 + (k % 2) * 0.35, yaw: yaw + k * 1.05 };
        b.add(far ? BLADE : CYL4, far ? { ...twig, sx: 0.32 * s, sz: 1 } : twig, shade(c.trunk, 0.8), c.trunk);
      }
    });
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
    b.twoShapes((far) => {
      const thick = far ? r * STEM5_WIDER : r;
      b.add(far ? STEM5 : STEM8, { x: x - half * cy, y: y + r, z: z + half * sy, sx: thick, sy: 2 * half, sz: thick,
        yaw, roll: -Math.PI / 2 }, shade(c.log, 0.75), c.log);
      if (far) return;
      b.add(CYL8, { x: x + half * cy, y: y + r, z: z - half * sy, sx: r * 0.98, sy: 0.02, sz: r * 0.98, yaw,
        roll: -Math.PI / 2 }, c.logEnd);
    });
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
    b.twoShapes((far) => {
      for (let at = 4; at < s - 1; at += 4) {
        const lit = isLit(h, at, TOWER_LIT); // somebody still at work: a taller, lit band
        b.add(far ? WALLS : BAND, { x, y: y + at, z, sx: w + 0.12, sy: lit ? 1.5 : 0.3, sz: d + 0.12, yaw,
          shine: lit ? WINDOW_SHINE : 0 }, lit ? shade(c.officeLight, WINDOW_LIGHT) : c.steel);
      }
    });
    block(b, x, y + s, z, w * 0.6, d * 0.6, 3, yaw, c.concrete);
    if (h % 3 === 0) {
      b.add(STEM4, { x, y: y + s + 3, z, sx: 0.15, sy: 7, sz: 0.15, yaw }, c.steel);
      b.add(BOX, { x, y: y + s + 10, z, sx: 0.5, sy: 0.5, sz: 0.5, yaw, shine: NEON_SHINE }, c.neon2);
    }
    if (h % 2 === 0) {
      const [px, pz] = turned(x, z, yaw, -w / 2, d / 2);
      b.add(BOX, { x: px, y: y + s * 0.45, z: pz, sx: 0.5, sy: s * 0.8, sz: 0.5, yaw, shine: NEON_SHINE },
        h % 4 ? c.neon1 : c.neon2);
    }
    return 0;
  },
  /// Tech city: a wide concrete office block with window bands and roof units.
  office(b, x, y, z, s, yaw, c, h) {
    const w = 12 + bits(h, 3) * 6;
    const d = 14 + bits(h, 9) * 8;
    block(b, x, y, z, w, d, s, yaw, shade(c.concrete, 0.8), c.concrete);
    b.twoShapes((far) => {
      for (let at = 2.2; at < s - 1; at += 3.5) {
        const lit = isLit(h, at, OFFICE_LIT);
        b.add(far ? WALLS : BAND, { x, y: y + at, z, sx: w + 0.12, sy: 1.5, sz: d + 0.12, yaw,
          shine: lit ? WINDOW_SHINE : 0 }, lit ? shade(c.officeLight, WINDOW_LIGHT) : shade(c.glass, 0.9));
      }
    });
    for (const [ox, oz] of [[-2, -3], [2.5, 2]]) {
      const [px, pz] = turned(x, z, yaw, ox, oz);
      b.add(STANDING, { x: px, y: y + s + 0.7, z: pz, sx: 2.4, sy: 1.4, sz: 2, yaw }, c.steel);
    }
    return 0;
  },
  /// Tech city: a double street lamp (an arm each way along the kerb).
  lamp(b, x, y, z, s, yaw, c) {
    b.twoShapes((far) => {
      b.add(far ? STEM3 : STEM6, { x, y, z, sx: 0.1, sy: 6, sz: 0.1, yaw }, shade(c.steel, 0.8), c.steel);
      if (!far) b.add(BOX, { x, y: y + 6, z, sx: 0.12, sy: 0.12, sz: 2.6, yaw }, c.steel);
      for (const oz of [-1.3, 1.3]) {
        const [px, pz] = turned(x, z, yaw, 0, oz);
        b.add(far ? WALLS : BOX, { x: px, y: y + 5.85, z: pz, sx: 0.4, sy: 0.18, sz: 0.7, yaw, shine: LAMP_SHINE }, c.lamp);
      }
    });
    return 0;
  },
  /// Tech city: a slim pylon with glowing panels.
  pylon(b, x, y, z, s, yaw, c, h) {
    b.add(STANDING, { x, y: y + 2, z, sx: 0.4, sy: 4, sz: 0.4, yaw }, c.steel);
    b.add(BOX, { x, y: y + 3.6, z, sx: 0.25, sy: 1.8, sz: 0.9, yaw, shine: NEON_SHINE }, h % 2 ? c.neon1 : c.neon2);
    b.add(BOX, { x, y: y + 2.2, z, sx: 0.22, sy: 0.6, sz: 0.7, yaw, shine: NEON_SHINE }, h % 2 ? c.neon2 : c.neon1);
    return 0;
  },
  /// Old city: a townhouse `s` m tall in one of three plaster colours, with
  /// rows of windows, a tiled roof and a chimney.
  townhouse(b, x, y, z, s, yaw, c, h, out) {
    const w = 7 + bits(h, 3) * 3; // across the road
    const d = 6 + bits(h, 7) * 2.5; // along it (lots are 9-10 m)
    const wall = [c.plaster, c.plaster2, c.plaster3][h % 3];
    block(b, x, y, z, w, d, s, yaw, shade(wall, 0.85), wall, WALLS);
    const panes = d > 7.5 ? 3 : 2;
    const glass = { dark: [0.05, 0.05, 0.07], light: shade(c.window, WINDOW_LIGHT), wall, pane: 1.3 };
    for (let at = 1.6; at < s - 1.5; at += 3) windows(b, x, y, z, w, d, at, panes, yaw, h, glass);
    b.twoShapes((far) => {
      b.add(far || out > FINE_TO ? PRISM : TILES, { x, y: y + s, z, sx: w + 0.5, sy: w * 0.42, sz: d + 0.3, yaw },
        shade(c.roofTile, 0.8), c.roofTile);
    });
    const [px, pz] = turned(x, z, yaw, w * 0.2, d * 0.3);
    if ((h >>> 9) % 4 === 0) b.note({ kind: "smoke", x: px, y: y + s + w * 0.35 + 0.8, z: pz, size: 1.2 });
    b.add(STANDING, { x: px, y: y + s + w * 0.35, z: pz, sx: 0.6, sy: 1.6, sz: 0.6, yaw }, c.stone);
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
    flag(b, x, y + s + 7.2, z, 2.4, 2.2, h >>> 4);
    return 0;
  },
  /// Old city: 14 m of city wall with battlements, now and then a round tower.
  wall(b, x, y, z, s, yaw, c, h) {
    const len = 14.2;
    block(b, x, y, z, 2, len, 6, yaw, shade(c.stone, 0.7), c.stone);
    b.twoShapes((far) => {
      // Far down the road the battlements stand behind one another: one strip.
      const [n, wide] = far ? [1, len] : [7, 1];
      for (let k = 0; k < n; k++) {
        const [px, pz] = turned(x, z, yaw, 0, (k + 0.5) / n * len - len / 2);
        b.add(STANDING, { x: px, y: y + 6.5, z: pz, sx: 2, sy: 1, sz: wide, yaw }, c.stone);
      }
      if (h % 4 === 0) {
        b.add(far ? STEM7 : STEM10, { x, y: y - SINK, z, sx: 3, sy: 11 + SINK, sz: 3, yaw }, shade(c.stone, 0.7), c.stone);
        b.add(far ? CONE7 : CONE10, { x, y: y + 11, z, sx: 3.4, sy: 4.5, sz: 3.4, yaw }, shade(c.roofTile, 0.8), c.roofTile);
      }
    });
    if (h % 4 === 0) flag(b, x, y + 15.3, z, 2.1, 2, h >>> 4);
    return 0;
  },
  /// Old city: an iron lantern post.
  lantern(b, x, y, z, s, yaw, c) {
    b.twoShapes((far) => {
      b.add(far ? STEM3 : STEM6, { x, y, z, sx: 0.08, sy: 3.2, sz: 0.08, yaw }, [0.05, 0.05, 0.05]);
      b.add(far ? WALLS : BOX, { x, y: y + 3.4, z, sx: 0.4, sy: 0.5, sz: 0.4, yaw, shine: LAMP_SHINE }, c.lamp);
    });
    b.add(CONE4, { x, y: y + 3.65, z, sx: 0.35, sy: 0.3, sz: 0.35, yaw: yaw + Math.PI / 4 }, [0.05, 0.05, 0.05]);
    return 0;
  },
  /// Village: a whitewashed or timber cottage `s` m wide with a thatched
  /// roof, a door and a chimney.
  cottage(b, x, y, z, s, yaw, c, h, out) {
    const w = s;
    const d = s * 1.3;
    const wall = h % 3 ? c.plaster : shade(c.timber, 1.4);
    block(b, x, y, z, w, d, s * 0.5, yaw, shade(wall, 0.85), wall, WALLS);
    windows(b, x, y, z, w, d, s * 0.28, 2, yaw, h,
      { dark: [0.06, 0.05, 0.05], light: shade(c.window, WINDOW_LIGHT), wall, pane: 0.8 });
    b.add(STANDING, { x, y: y + 0.9, z, sx: w + 0.1, sy: 1.8, sz: 0.9, yaw }, c.timber);
    b.twoShapes((far) => {
      b.add(far || out > FINE_TO ? PRISM : THATCH, { x, y: y + s * 0.5, z, sx: w + 0.8, sy: s * 0.55, sz: d + 0.6, yaw },
        shade(c.thatch, 0.75), c.thatch);
    });
    const [px, pz] = turned(x, z, yaw, w * 0.18, -d * 0.32);
    if ((h >>> 9) % 2) b.note({ kind: "smoke", x: px, y: y + s * 0.85 + 0.8, z: pz, size: 1.1 });
    b.add(STANDING, { x: px, y: y + s * 0.85, z: pz, sx: 0.6, sy: 1.6, sz: 0.6, yaw }, c.stone);
    return 0;
  },
  /// Village: a red barn `s` m wide with a dark roof and big doors.
  barn(b, x, y, z, s, yaw, c) {
    const d = s * 1.6;
    block(b, x, y, z, s, d, s * 0.55, yaw, shade(c.barnRed, 0.8), c.barnRed, WALLS);
    b.add(PRISM, { x, y: y + s * 0.55, z, sx: s + 0.6, sy: s * 0.45, sz: d + 0.4, yaw }, shade(c.timber, 0.8), c.timber);
    b.add(STANDING, { x, y: y + s * 0.2, z, sx: s + 0.1, sy: s * 0.4, sz: s * 0.4, yaw }, shade(c.timber, 0.7));
    return 0;
  },
  /// Village: a haystack.
  haystack(b, x, y, z, s, yaw, c) {
    b.add(STEM8, { x, y, z, sx: 0.5 * s, sy: 0.45 * s, sz: 0.5 * s, yaw }, shade(c.hay, 0.75), c.hay);
    b.add(CONE7, { x, y: y + 0.45 * s, z, sx: 0.52 * s, sy: 0.4 * s, sz: 0.52 * s, yaw }, c.hay, shade(c.hay, 1.1));
    return 0.55 * s;
  },
  /// Village: a stone well with a little roof.
  well(b, x, y, z, s, yaw, c) {
    b.twoShapes((far) => {
      b.add(far ? STEM5 : CYL10, { x, y, z, sx: 0.8, sy: 0.8, sz: 0.8, yaw }, shade(c.stone, 0.8), c.stone);
      for (const ox of far ? [] : [-0.7, 0.7]) {
        const [px, pz] = turned(x, z, yaw, ox, 0);
        b.add(WALLS, { x: px, y: y + 1.1, z: pz, sx: 0.12, sy: 2.2, sz: 0.12, yaw }, c.timber);
      }
    });
    b.add(PRISM, { x, y: y + 2.1, z, sx: 1.9, sy: 0.7, sz: 1.4, yaw: yaw + Math.PI / 2 }, shade(c.thatch, 0.8), c.thatch);
    return 0.9;
  },
  /// Village: 6 m of wooden fence along the road.
  fence(b, x, y, z, s, yaw, c) {
    b.twoShapes((far) => {
      for (const oz of [-3, 0, 3]) {
        const [px, pz] = turned(x, z, yaw, 0, oz);
        b.add(far ? FRONT : STANDING, { x: px, y: y + 0.55, z: pz, sx: 0.12, sy: 1.1, sz: 0.12, yaw },
          shade(c.fence, 0.8), c.fence);
      }
      for (const at of [0.45, 0.9]) {
        b.add(far ? SLAT : RAIL, { x, y: y + at, z, sx: 0.06, sy: 0.1, sz: 6, yaw }, c.fence);
      }
    });
    return 0;
  },
  /// Village: a windmill `s` m tall; its four sails turn (life.js).
  windmill(b, x, y, z, s, yaw, c) {
    b.add(SPIRE, { x, y: y - SINK, z, sx: 0.22 * s, sy: s * 0.8 + SINK, sz: 0.22 * s, yaw }, shade(c.plaster, 0.8), c.plaster);
    b.add(CONE7, { x, y: y + s * 0.8, z, sx: 0.16 * s, sy: 0.18 * s, sz: 0.16 * s, yaw }, shade(c.roofTile, 0.8), c.roofTile);
    // The hub, and the axle to it.
    const [hx, hz] = turned(x, z, yaw, -0.2 * s, 0);
    const [ax, az] = turned(x, z, yaw, -0.14 * s, 0);
    b.add(BOX, { x: ax, y: y + s * 0.78, z: az, sx: 0.14 * s, sy: 0.03 * s, sz: 0.03 * s, yaw }, c.timber);
    b.note({ kind: "sails", x: hx, y: y + s * 0.78, z: hz, yaw, size: 0.48 * s, color: c.sail });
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
    for (const side of [-1, 1]) {
      const ox = side * (GATE.width / 2 - 0.3);
      flag(b, x + ox * cy, y + GATE.height + GATE.board, z - ox * sy, 2, 1.7, side > 0 ? 0 : 2);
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
