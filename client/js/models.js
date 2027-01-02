// 3D horses and riders, built from simple solids (ellipsoids, tapered
// cylinders, cones) with vertex colours. Each model is one skinned mesh:
// every part follows one bone (legs, neck, tail, the rider's torso and
// legs...), up close two where a joint bends (M39 E: knees, hocks, the foot
// of the neck), so a whole horse and rider is a single draw call. The shape
// is built once and painted once per look; each rider only owns its bones.
//
// Model space: metres, y up, the horse faces -z, +x is its right side,
// hooves on y = 0.

import * as THREE from "../vendor/three/three.module.js";

const COATS = [
  { horse: "#8a5330", light: "#a8693f", dark: "#5e3820", tail: "#3b2414" }, // chestnut
  { horse: "#4a3326", light: "#5f4434", dark: "#2e1f17", tail: "#15100c" }, // dark bay
  { horse: "#b9b4ad", light: "#d6d2cc", dark: "#8a857f", tail: "#efece6" }, // grey
  { horse: "#c99a52", light: "#ddb36d", dark: "#9c7238", tail: "#f0e2c0" }, // palomino
  { horse: "#2b2522", light: "#3e3531", dark: "#191513", tail: "#0d0b0a" }, // black
];
const OUTFITS = [
  { shirt: "#2f6db3", shirtDark: "#24558c", blanket: "#c23b3b", scarf: "#f2a541" }, // player
  { shirt: "#3f9a4a", shirtDark: "#2f7838", blanket: "#e0c03a", scarf: "#f4f1e8" },
  { shirt: "#8a4fb3", shirtDark: "#6c3c8e", blanket: "#3a9ad1", scarf: "#f2c14e" },
  { shirt: "#e07a2e", shirtDark: "#b55f20", blanket: "#2f4d7a", scarf: "#ffffff" },
  { shirt: "#2aa3a0", shirtDark: "#1f7d7b", blanket: "#d8572e", scarf: "#f7d85c" },
  { shirt: "#c8323b", shirtDark: "#9c252d", blanket: "#f0ead8", scarf: "#2b2b2b" },
  { shirt: "#e8d44a", shirtDark: "#bba833", blanket: "#4a2f6b", scarf: "#c23b3b" },
  { shirt: "#e9e5dc", shirtDark: "#bdb8ad", blanket: "#2e7d4f", scarf: "#e07a2e" },
];
/// Bots all wear this plain grey (M18), which no player gets, so people
/// stand out at a glance.
const BOT_OUTFIT = { shirt: "#8b9096", shirtDark: "#676c72", blanket: "#75797e", scarf: "#a9adb1" };
const BOT_HELMET = "#5d6166";
// Rider looks (M26 E), so riders tell apart at a glance: a helmet colour, a
// stripe over the helmet or not, and a pattern on the jacket in the scarf's
// colour: none, a band round the chest, a sash across it, or shoulders.
const HELMETS = ["#2b2b2b", "#f4f1e8", "#c23b3b", "#2f6db3", "#f2c14e", "#3f9a4a"];
export const PATTERNS = ["plain", "band", "sash", "shoulders"];
const TRIM = "#f2c14e";
const PANTS = "#e8dcc0";
const BOOT = "#3a2616";
const EYE = "#140d0a";
const SKIN = "#d9a77c";
const HOOF = "#2a1a10";
const LEATHER = "#5a3a22";
const SOCK = "#efe9df";

/// Colours for a rider id. The local player always wears the first outfit
/// with a band and a striped dark helmet; bots are grey and plain; other
/// players pick the rest by id. `key` names the whole combination, `rider`
/// the rider's part of it.
export function lookFor(id, isMe = false, isBot = false) {
  const bot = isBot && !isMe;
  const outfit = isMe ? 0 : bot ? "bot" : 1 + (id % (OUTFITS.length - 1));
  const coat = (id * 7 + 3) % COATS.length;
  const socks = (id * 13 + 5) % 4 === 0;
  const helmet = isMe ? 0 : bot ? -1 : (id * 5 + 1) % HELMETS.length;
  const stripe = isMe || (!bot && (id * 3 + 1) % 2 === 0);
  const pattern = isMe ? 1 : bot ? 0 : (id * 11 + 2) % PATTERNS.length;
  const rider = `${outfit}-${helmet}-${stripe ? 1 : 0}-${pattern}`;
  return {
    ...COATS[coat], ...(bot ? BOT_OUTFIT : OUTFITS[outfit]), socks, outfit, helmet: HELMETS[helmet] ?? BOT_HELMET,
    stripe, pattern, rider, key: `${coat}-${socks ? 1 : 0}-${rider}`,
  };
}

// ---- Bones -------------------------------------------------------------------

// [parent, pivot] per bone; children are listed after their parents.
const HORSE_BONES = [
  [-1, [0, 0, 0]], // 0 root
  [0, [0, 1.25, 0]], // 1 body
  [1, [0, 1.45, -0.75]], // 2 neck + head
  [1, [0, 1.5, 0.95]], // 3 tail
  [1, [-0.17, 1.1, -0.58]], // 4 front left, upper
  [1, [0.17, 1.1, -0.58]], // 5 front right
  [1, [-0.19, 1.1, 0.6]], // 6 hind left
  [1, [0.19, 1.1, 0.6]], // 7 hind right
  [4, [-0.17, 0.56, -0.58]], // 8 front left, lower
  [5, [0.17, 0.56, -0.58]], // 9
  [6, [-0.19, 0.56, 0.62]], // 10
  [7, [0.19, 0.56, 0.62]], // 11
  [1, [0, 1.68, 0.05]], // 12 rider (scaled to nothing when riderless)
  [12, [0, 1.72, 0.05]], // 13 rider torso, arms, head
  [12, [-0.14, 1.74, 0.06]], // 14 rider left leg
  [12, [0.14, 1.74, 0.06]], // 15 rider right leg
  [13, [0, 2.36, 0.12]], // 16 scarf
  [3, [0, 1.3, 1.08]], // 17 tail, the long hair (M26 E)
  [2, [0, 1.9, -0.84]], // 18 mane, on the crest of the neck
];
const B = { body: 1, neck: 2, tail: 3, upper: [4, 5, 6, 7], lower: [8, 9, 10, 11], rider: 12, torso: 13,
  legL: 14, legR: 15, scarf: 16, tailHair: 17, mane: 18 };
// The crest of the neck, from the withers to the poll: the mane hangs from
// it and swings about it.
const CREST = [[0, 1.62, -0.6], [0, 2.17, -1.06]];
const CREST_AXIS = new THREE.Vector3(0, CREST[1][1] - CREST[0][1], CREST[1][2] - CREST[0][2]).normalize();

const PERSON_BONES = [
  [-1, [0, 0, 0]], // 0 root
  [0, [0, 0.95, 0]], // 1 hips
  [1, [0, 1.0, 0]], // 2 torso + head
  [1, [-0.1, 0.95, 0]], // 3 left leg
  [1, [0.1, 0.95, 0]], // 4 right leg
  [2, [-0.22, 1.42, 0]], // 5 left arm
  [2, [0.22, 1.42, 0]], // 6 right arm
];

// ---- Geometry ----------------------------------------------------------------

const ball = (around, down) => new THREE.SphereGeometry(1, around, down);

/// Horses and riders come in three levels of detail: from `from` metres off
/// the camera the next one looks the same. `balls`: the ball for round parts
/// up to so big (their longest radius, m): the smaller the part, the fewer
/// faces it takes to look as round (M39 B; an eye had as many as the
/// belly). `around`: faces around a cylinder at most. `fine`: small things
/// only seen up close (eyes, nostrils, straps, knees).
const DETAIL = [
  { from: 0, balls: [[0.05, ball(6, 4)], [0.1, ball(8, 6)], [0.16, ball(10, 8)], [Infinity, ball(14, 10)]],
    around: 16, fine: true },
  { from: 22, balls: [[0.1, ball(6, 4)], [Infinity, ball(8, 6)]], around: 7, fine: false },
  { from: 55, balls: [[Infinity, ball(6, 4)]], around: 5, fine: false },
];
const DETAIL_KEEP = 2; // m nearer before the finer one comes back, so it doesn't flicker

/// The level for something `d` metres ahead of the camera that had level
/// `was`; behind the camera the simplest will do.
export function detailAt(d, was = 0) {
  if (d < -3) return DETAIL.length - 1;
  const level = (dist) => DETAIL.findLastIndex((l) => dist >= l.from);
  const now = Math.max(0, level(d));
  return now < was && level(d + DETAIL_KEEP) >= was ? was : now;
}

// Cattle and horses farther than this (m) from the camera are posed every
// other frame (M25 C, M48 C): half of them one frame, the others the next.
const POSE_EVERY_FRAME = 40;

/// Is the `k`-th head of a herd (or rider `k`), `d` m from the camera, posed
/// on frame number `frame`?
export function posedOnFrame(k, d, frame) {
  return Math.abs(d) <= POSE_EVERY_FRAME || (k + frame) % 2 === 0;
}

const Y = new THREE.Vector3(0, 1, 0);
const Z = new THREE.Vector3(0, 0, 1);

/// 0 at `from`, 1 at `to`, smoothly between them (also when `from` > `to`).
function smooth(from, to, v) {
  const t = Math.min(1, Math.max(0, (v - from) / (to - from)));
  return t * t * (3 - 2 * t);
}

// Shade baked into the colours (M39 E): every point is darker the more of
// the other parts it faces: the belly between the legs, under the saddle and
// the rider, below the jaw and the helmet. For it each part counts as the
// ball that fits its box, stretched like it; SHADE_DEEP is how dark a point
// right at one is, SHADE_MOST the most in all. Beyond SHADE_REACH of its own
// size a part shades nothing, nor do parts smaller than SHADE_SMALL m.
const SHADE_DEEP = 0.75;
const SHADE_MOST = 0.55;
const SHADE_REACH = 2.2;
const SHADE_SMALL = 0.05;

// How strongly the sun gleams on things (M39 E): coats, helmets, leather
// and hooves; the rest is cloth and hair. By colour name or colour.
const SHEEN = {
  horse: 0.3, light: 0.3, dark: 0.22, sock: 0.15, coat: 0.12, patch: 0.12, helmet: 0.9, helmetStripe: 0.9,
  [LEATHER]: 0.35, [BOOT]: 0.45, [HOOF]: 0.3, [EYE]: 1,
};
const SHEEN_SHARP = 26; // the higher the smaller the gleam

/// Collects parts (each on one bone, coloured bottom to top) into one
/// skinned shape. Colours are "#rrggbb", or names looked up when the shape
/// is painted (see `paint`).
export class Parts {
  constructor(detail = DETAIL[0]) {
    this.list = [];
    this.detail = detail;
  }

  /// Faces around something round: `n`, or as many as this detail has.
  around(n) {
    return Math.min(n, this.detail.around);
  }

  /// `bend`: { bone, by } when some of it follows a second bone: how much
  /// (0-1) at height y is by(y).
  add(geo, matrix, bone, color, top = color, bend = null) {
    if (!geo.boundingBox) geo.computeBoundingBox();
    const half = geo.boundingBox.getSize(new THREE.Vector3()).multiplyScalar(0.5).clampScalar(0.01, 100);
    const ball = matrix.clone().multiply(new THREE.Matrix4().compose(
      geo.boundingBox.getCenter(new THREE.Vector3()), new THREE.Quaternion(), half));
    // (Not `geo.clone()`: that builds three.js's default ball or cylinder first.)
    this.list.push({ g: new THREE.BufferGeometry().copy(geo).applyMatrix4(matrix), bone, color, top, bend, ball });
  }

  /// A tube through `rings` ([x, y, z, radius], from one end to the other),
  /// each square to the way the tube goes there, with smooth sides.
  tube(rings, bone, color, top, bend = null, seg = 12) {
    const n = this.around(seg);
    const pos = [];
    const nor = [];
    const index = [];
    const [a, b, along, u, v] = Array.from({ length: 5 }, () => new THREE.Vector3());
    rings.forEach(([x, y, z, r], k) => {
      const [before, after] = [rings[Math.max(0, k - 1)], rings[Math.min(rings.length - 1, k + 1)]];
      along.copy(b.fromArray(after)).sub(a.fromArray(before));
      const lean = (before[3] - after[3]) / along.length(); // the sides lean by how fast it gets thinner
      along.normalize();
      u.crossVectors(along, Z).normalize();
      v.crossVectors(u, along);
      for (let j = 0; j <= n; j++) {
        const c = Math.cos((j / n) * Math.PI * 2);
        const s = Math.sin((j / n) * Math.PI * 2);
        a.set(0, 0, 0).addScaledVector(u, c).addScaledVector(v, s);
        pos.push(x + a.x * r, y + a.y * r, z + a.z * r);
        a.addScaledVector(along, lean).normalize();
        nor.push(a.x, a.y, a.z);
        if (!k || !j) continue;
        const at = k * (n + 1) + j;
        const below = at - n - 1;
        index.push(below - 1, at - 1, below, below, at - 1, at);
      }
    });
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
    geo.setAttribute("normal", new THREE.Float32BufferAttribute(nor, 3));
    geo.setIndex(index);
    this.add(geo, new THREE.Matrix4(), bone, color, top, bend);
    geo.dispose();
  }

  ellipsoid(center, radii, bone, color, top, rot = [0, 0, 0], bend = null) {
    const m = new THREE.Matrix4().compose(
      new THREE.Vector3(...center),
      new THREE.Quaternion().setFromEuler(new THREE.Euler(...rot)),
      new THREE.Vector3(...radii),
    );
    const size = Math.max(...radii);
    this.add(this.detail.balls.find(([most]) => size <= most)[1], m, bone, color, top, bend);
  }

  /// A tapered cylinder from point a (radius ra) to point b (radius rb).
  limb(a, b, ra, rb, bone, color, top, seg = 10) {
    const va = new THREE.Vector3(...a);
    const vb = new THREE.Vector3(...b);
    const dir = vb.clone().sub(va);
    const len = dir.length();
    const geo = new THREE.CylinderGeometry(rb, ra, len, this.around(seg), 1);
    const m = new THREE.Matrix4().compose(
      va.clone().add(vb).multiplyScalar(0.5),
      new THREE.Quaternion().setFromUnitVectors(Y, dir.normalize()),
      new THREE.Vector3(1, 1, 1),
    );
    this.add(geo, m, bone, color, top);
    geo.dispose();
  }

  box(center, size, bone, color, rot = [0, 0, 0]) {
    const m = new THREE.Matrix4().compose(
      new THREE.Vector3(...center),
      new THREE.Quaternion().setFromEuler(new THREE.Euler(...rot)),
      new THREE.Vector3(...size),
    );
    this.add(BOX_GEO, m, bone, color);
  }

  /// How light each point is (SHADE_DEEP), one number a vertex, part after
  /// part: 1 where no other part is in front of it. (Plain numbers: a horse
  /// has 8000 points and 70 parts.)
  shade() {
    const balls = this.list.map(({ ball }) => {
      const e = ball.elements;
      const size = Math.max(...[0, 4, 8].map((k) => Math.hypot(e[k], e[k + 1], e[k + 2])));
      return size < SHADE_SMALL ? null : { into: ball.clone().invert().elements, out: e, reach: size * SHADE_REACH };
    });
    const light = new Float32Array(this.list.reduce((sum, { g }) => sum + g.attributes.position.count, 0));
    let at = 0;
    this.list.forEach(({ g }, own) => {
      g.computeBoundingSphere();
      const { center, radius } = g.boundingSphere;
      const near = balls.filter((b, k) => b && k !== own
        && Math.hypot(b.out[12] - center.x, b.out[13] - center.y, b.out[14] - center.z) < radius + b.reach);
      const P = g.attributes.position.array;
      const N = g.attributes.normal.array;
      for (let i = 0; i < P.length; i += 3) {
        let left = 1;
        for (const { into: m, out: e } of near) {
          // As the ball sees it: a ball of radius 1 round the middle.
          const x = m[0] * P[i] + m[4] * P[i + 1] + m[8] * P[i + 2] + m[12];
          const y = m[1] * P[i] + m[5] * P[i + 1] + m[9] * P[i + 2] + m[13];
          const z = m[2] * P[i] + m[6] * P[i + 1] + m[10] * P[i + 2] + m[14];
          const far = Math.sqrt(x * x + y * y + z * z);
          if (far > SHADE_REACH) continue;
          const nx = e[0] * N[i] + e[1] * N[i + 1] + e[2] * N[i + 2];
          const ny = e[4] * N[i] + e[5] * N[i + 1] + e[6] * N[i + 2];
          const nz = e[8] * N[i] + e[9] * N[i + 1] + e[10] * N[i + 2];
          const facing = -(nx * x + ny * y + nz * z) / Math.max(1e-6, far * Math.sqrt(nx * nx + ny * ny + nz * nz));
          if (facing > 0) left *= 1 - SHADE_DEEP * facing * (1 - smooth(1, SHADE_REACH, far)) / Math.max(1, far * far);
        }
        light[at++] = Math.max(1 - SHADE_MOST, left);
      }
    });
    return light;
  }

  /// The parts as one geometry without colours, and what `paint` needs to
  /// add them: { geo, height (per vertex: 0-1 from its part's bottom to its
  /// top), light (per vertex: `shade`), parts [{ count (vertices), color,
  /// top }] }.
  shape() {
    const verts = this.list.reduce((sum, { g }) => sum + g.attributes.position.count, 0);
    const pos = new Float32Array(verts * 3);
    const nor = new Float32Array(verts * 3);
    const skinIndex = new Uint16Array(verts * 4);
    const skinWeight = new Float32Array(verts * 4);
    const height = new Float32Array(verts);
    const sheen = new Float32Array(verts);
    const light = this.shade();
    const index = [];
    const parts = [];
    let o = 0;
    for (const { g, bone, color, top, bend } of this.list) {
      const P = g.attributes.position;
      pos.set(P.array, o * 3);
      nor.set(g.attributes.normal.array, o * 3);
      let lo = Infinity;
      let hi = -Infinity;
      for (let i = 0; i < P.count; i++) {
        lo = Math.min(lo, P.getY(i));
        hi = Math.max(hi, P.getY(i));
      }
      for (let i = 0; i < P.count; i++) {
        height[o + i] = hi > lo ? (P.getY(i) - lo) / (hi - lo) : 1;
        const second = bend ? bend.by(P.getY(i)) : 0;
        skinIndex[(o + i) * 4] = bone;
        skinWeight[(o + i) * 4] = 1 - second;
        skinIndex[(o + i) * 4 + 1] = bend?.bone ?? 0;
        skinWeight[(o + i) * 4 + 1] = second;
      }
      sheen.fill(SHEEN[top] ?? 0, o, o + P.count);
      const idx = g.index;
      if (idx) for (let i = 0; i < idx.count; i++) index.push(o + idx.getX(i));
      else for (let i = 0; i < P.count; i++) index.push(o + i);
      parts.push({ count: P.count, color, top });
      o += P.count;
      g.dispose();
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
    geo.setAttribute("normal", new THREE.BufferAttribute(nor, 3));
    geo.setAttribute("skinIndex", new THREE.Uint16BufferAttribute(skinIndex, 4));
    geo.setAttribute("skinWeight", new THREE.BufferAttribute(skinWeight, 4));
    geo.setAttribute("sheen", new THREE.BufferAttribute(sheen, 1));
    geo.setIndex(index);
    return { geo, height, light, parts };
  }
}

/// A shape (Parts.shape) in colours: a geometry sharing everything but its
/// colours with every other one painted from it, so a new rider's look costs
/// next to nothing (building a whole horse held up a frame). `colors`: name
/// -> "#rrggbb".
export function paint({ geo, height, light, parts }, colors = {}) {
  const col = new Float32Array(height.length * 3);
  const from = new THREE.Color();
  const to = new THREE.Color();
  let v = 0;
  for (const { count, color, top } of parts) {
    from.set(colors[color] ?? color);
    to.set(colors[top] ?? top);
    for (let i = 0; i < count; i++, v++) {
      const t = height[v];
      const lit = light[v];
      col[v * 3] = (from.r + (to.r - from.r) * t) * lit;
      col[v * 3 + 1] = (from.g + (to.g - from.g) * t) * lit;
      col[v * 3 + 2] = (from.b + (to.b - from.b) * t) * lit;
    }
  }
  const out = new THREE.BufferGeometry();
  for (const [name, attribute] of Object.entries(geo.attributes)) out.setAttribute(name, attribute);
  out.setAttribute("color", new THREE.BufferAttribute(col, 3));
  out.setIndex(geo.index);
  out.setDrawRange(geo.drawRange.start, geo.drawRange.count);
  out.userData.shadow = geo.userData.shadow;
  return out;
}
const BOX_GEO = new THREE.BoxGeometry(1, 1, 1);

/// The horse with its rider; colour names as in `colorsOf`.
function horseShape(detail) {
  const p = new Parts(detail);
  const [horse, light, dark, tail] = ["horse", "light", "dark", "tail"];
  // Body: barrel, chest and rump, darker underneath.
  p.ellipsoid([0, 1.27, 0], [0.34, 0.37, 0.8], B.body, dark, light);
  p.ellipsoid([0, 1.3, -0.62], [0.31, 0.4, 0.38], B.body, dark, horse);
  p.ellipsoid([0, 1.33, 0.58], [0.36, 0.39, 0.44], B.body, dark, light);
  // Saddle cloth over the back, trimmed, and the saddle on top.
  const cloth = new THREE.CylinderGeometry(0.385, 0.385, 0.78, p.around(16), 1, true, Math.PI - 1.75, 3.5);
  const flat = new THREE.Matrix4().makeRotationX(Math.PI / 2).setPosition(0, 1.28, 0.04);
  p.add(cloth, flat, B.body, "blanket");
  cloth.dispose();
  for (const z of [-0.36, 0.44]) {
    const band = new THREE.CylinderGeometry(0.392, 0.392, 0.06, p.around(16), 1, true, Math.PI - 1.78, 3.56);
    p.add(band, new THREE.Matrix4().makeRotationX(Math.PI / 2).setPosition(0, 1.28, z), B.body, TRIM);
    band.dispose();
  }
  p.ellipsoid([0, 1.66, 0.02], [0.2, 0.08, 0.32], B.body, LEATHER);
  p.ellipsoid([0, 1.72, 0.27], [0.17, 0.08, 0.07], B.body, LEATHER);
  // Neck, mane and head: a broad forehead, deep cheeks, a narrower muzzle.
  if (p.detail.fine) {
    // Growing out of the chest: its foot stays with the body.
    p.tube([[0, 1.22, -0.6, 0.27], [0, 1.42, -0.72, 0.25], [0, 1.58, -0.83, 0.215], [0, 1.78, -0.97, 0.18],
      [0, 2.0, -1.12, 0.15]], B.neck, horse, light, { bone: B.body, by: (y) => 1 - smooth(1.3, 1.62, y) });
  } else {
    p.limb([0, 1.4, -0.7], [0, 2.0, -1.12], 0.25, 0.15, B.neck, horse, light);
  }
  p.limb(CREST[0], CREST[1], 0.05, 0.045, B.neck, tail, tail, 4);
  maneShape(p, tail);
  p.ellipsoid([0, 1.98, -1.34], [0.13, 0.15, 0.3], B.neck, horse, light, [-0.6, 0, 0]);
  p.ellipsoid([0, 1.93, -1.24], [0.135, 0.13, 0.15], B.neck, dark, horse, [-0.4, 0, 0]);
  p.ellipsoid([0, 1.83, -1.55], [0.11, 0.11, 0.13], B.neck, dark);
  for (const x of [-0.07, 0.07]) p.limb([x, 2.12, -1.2], [x * 1.3, 2.28, -1.17], 0.035, 0.008, B.neck, dark, dark, 6);
  p.ellipsoid([0, 2.13, -1.27], [0.05, 0.05, 0.09], B.neck, tail);
  if (p.detail.fine) {
    for (const side of [-1, 1]) {
      p.ellipsoid([side * 0.118, 2.04, -1.3], [0.028, 0.034, 0.042], B.neck, EYE);
      p.ellipsoid([side * 0.05, 1.79, -1.64], [0.022, 0.022, 0.02], B.neck, EYE);
      // The bridle: a cheek strap and the noseband.
      p.limb([side * 0.12, 2.12, -1.24], [side * 0.105, 1.85, -1.5], 0.012, 0.012, B.neck, LEATHER, LEATHER, 4);
    }
    p.ellipsoid([0, 1.86, -1.5], [0.118, 0.035, 0.1], B.neck, LEATHER, LEATHER, [-0.6, 0, 0]);
  }
  // Tail: the dock on the tail bone, the long hair on its own (M26 E).
  p.limb([0, 1.5, 0.95], [0, 1.3, 1.08], 0.07, 0.09, B.tail, tail);
  p.limb([0, 1.3, 1.08], [0, 1.0, 1.15], 0.09, 0.12, B.tailHair, tail);
  p.limb([0, 1.0, 1.15], [0, 0.7, 1.2], 0.12, 0.04, B.tailHair, tail);
  // Legs: upper parts to the knees/hocks, then cannons, fetlocks and hooves.
  HORSE_BONES.slice(4, 8).forEach(([, [x, , z]], k) => {
    const hind = k >= 2;
    const upper = B.upper[k];
    const lower = B.lower[k];
    const sock = hind ? "sock" : dark;
    if (p.detail.fine) {
      // One leg from top to hoof that bends at the knee or hock: around it
      // the skin follows both bones (M39 E).
      const joint = { bone: lower, by: (y) => 1 - smooth(0.47, 0.67, y) };
      const back = hind ? 0.02 : 0;
      p.tube([[x, 1.12, z, hind ? 0.12 : 0.11], [x, 0.86, z + back * 0.5, hind ? 0.1 : 0.092],
        [x, 0.7, z + back, 0.072], [x, 0.63, z + back, 0.067], [x, 0.57, z + back, 0.066]], upper, dark, horse, joint);
      p.tube([[x, 0.57, z + back, 0.066], [x, 0.51, z + back, 0.062], [x, 0.44, z + back * 0.8, 0.054],
        [x, 0.28, z + back * 0.4, 0.048], [x, 0.12, z, 0.052]], upper, sock, sock, joint);
      // The thigh, or the forearm's muscle; the knee or hock; the coronet over the hoof.
      if (hind) {
        p.ellipsoid([x * 1.05, 1.08, z + 0.02], [0.14, 0.27, 0.22], upper, horse, horse, [0, 0, 0],
          { bone: B.body, by: (y) => 0.7 * smooth(1.0, 1.3, y) });
      } else {
        p.ellipsoid([x, 0.92, z - 0.02], [0.1, 0.17, 0.11], upper, dark, horse);
      }
      p.ellipsoid([x, 0.57, z + (hind ? 0.04 : -0.01)], [0.07, 0.07, 0.075], upper, sock, sock, [0, 0, 0], joint);
      p.limb([x, 0.09, z - 0.005], [x, 0.13, z], 0.07, 0.06, lower, dark, dark, 8);
    } else {
      if (hind) p.ellipsoid([x * 1.05, 1.08, z + 0.02], [0.14, 0.27, 0.22], upper, horse, horse);
      p.limb([x, 1.12, z], [x, 0.56, z + (hind ? 0.02 : 0)], hind ? 0.12 : 0.11, 0.065, upper, dark, horse);
      p.limb([x, 0.58, z + (hind ? 0.02 : 0)], [x, 0.12, z], 0.06, 0.05, lower, sock);
    }
    p.ellipsoid([x, 0.14, z], [0.065, 0.07, 0.07], lower, sock);
    p.limb([x, 0, z - 0.01], [x, 0.1, z], 0.08, 0.065, lower, HOOF, HOOF, 8);
  });
  // Rider: legs along the horse's sides.
  for (const [side, bone] of [[-1, B.legL], [1, B.legR]]) {
    p.limb([side * 0.14, 1.74, 0.06], [side * 0.4, 1.53, -0.18], 0.085, 0.07, bone, PANTS);
    p.limb([side * 0.4, 1.53, -0.18], [side * 0.42, 1.12, -0.08], 0.065, 0.06, bone, BOOT);
    p.ellipsoid([side * 0.42, 1.08, -0.15], [0.06, 0.05, 0.12], bone, BOOT);
  }
  // Rider: seat, torso, arms to the reins, head and helmet.
  p.ellipsoid([0, 1.77, 0.08], [0.17, 0.11, 0.14], B.torso, PANTS);
  p.ellipsoid([0, 2.04, 0.05], [0.2, 0.3, 0.14], B.torso, "shirtDark", "shirt");
  jacket(p, [0, 2.04, 0.05], B.torso);
  for (const side of [-1, 1]) {
    p.limb([side * 0.22, 2.24, 0.05], [side * 0.21, 1.99, -0.12], 0.06, 0.05, B.torso, "shirtDark");
    p.limb([side * 0.21, 1.99, -0.12], [side * 0.12, 1.87, -0.38], 0.05, 0.042, B.torso, "shirtDark");
    p.ellipsoid([side * 0.12, 1.86, -0.4], [0.045, 0.045, 0.05], B.torso, SKIN);
  }
  p.limb([0, 2.28, 0.04], [0, 2.4, 0.03], 0.055, 0.05, B.torso, SKIN);
  p.limb([0, 2.31, 0.05], [0, 2.38, 0.05], 0.085, 0.08, B.torso, "scarf");
  p.ellipsoid([0, 2.49, 0.02], [0.115, 0.13, 0.12], B.torso, SKIN);
  helmet(p, [0, 2.55, 0.04], B.torso);
  // Scarf tails streaming back from the neck.
  p.box([0.03, 2.36, 0.33], [0.1, 0.02, 0.42], B.scarf, "scarf", [0, 0.08, 0]);
  p.box([-0.04, 2.34, 0.3], [0.08, 0.02, 0.34], B.scarf, "scarf", [0, -0.12, 0]);
  return p.shape();
}

/// The mane (M26 E): strands of hair falling to the horse's right from the
/// crest, longer toward the withers, on the mane bone so they can swing.
function maneShape(p, color) {
  const n = p.detail.fine ? 9 : 5;
  for (let k = 0; k < n; k++) {
    const t = (k + 0.5) / n;
    const at = CREST[0].map((v, i) => v + (CREST[1][i] - v) * t);
    const long = 0.24 - t * 0.12;
    p.box([at[0] + 0.07, at[1] - long * 0.38, at[2] - 0.01], [0.025, long, 0.62 / n + 0.02], B.mane, color,
      [0, 0, 0.35]);
  }
}

/// The rider's jacket over the chest (an ellipsoid at `chest`): the
/// shoulders and the pattern's parts, painted in the jacket's own colours
/// unless the look has that pattern (see colorsOf).
function jacket(p, chest, bone) {
  const [x, y, z] = chest;
  p.ellipsoid([x, y + 0.2, z], [0.24, 0.08, 0.13], bone, "shoulders");
  // A band round the chest and a sash from the right hip to the left
  // shoulder: thin rings a little proud of it.
  p.ellipsoid([x, y + 0.05, z], [0.206, 0.045, 0.146], bone, "band");
  p.ellipsoid([x, y + 0.02, z], [0.232, 0.04, 0.147], bone, "sash", "sashTop", [0, 0, 0.62]);
}

/// A helmet on a head whose top is at `at`, with its peak, and a stripe over
/// it front to back (in the helmet's colour unless the look has one).
function helmet(p, at, bone) {
  const [x, y, z] = at;
  p.ellipsoid([x, y, z], [0.135, 0.11, 0.14], bone, "helmet");
  p.ellipsoid([x, y - 0.04, z - 0.12], [0.11, 0.015, 0.07], bone, "helmet");
  p.ellipsoid([x, y + 0.005, z], [0.035, 0.11, 0.145], bone, "helmetStripe");
}

/// Cattle (M23) on the horse's bones (no rider): a deep barrel, short thick
/// neck, broad head with horns, a thin tail with a tuft. Colour names: coat,
/// light, dark, patch.
function cowShape(detail) {
  const p = new Parts(detail);
  const [coat, light, dark, patch] = ["coat", "light", "dark", "patch"];
  p.ellipsoid([0, 1.18, 0.02], [0.43, 0.42, 0.88], B.body, dark, coat);
  p.ellipsoid([0, 1.22, -0.6], [0.38, 0.44, 0.4], B.body, dark, coat);
  p.ellipsoid([0, 1.24, 0.62], [0.4, 0.4, 0.38], B.body, dark, light);
  // Patches on the flanks and back (the coat's own colour on plain cattle).
  p.ellipsoid([0.3, 1.25, -0.1], [0.16, 0.26, 0.32], B.body, patch);
  p.ellipsoid([-0.31, 1.18, 0.3], [0.15, 0.22, 0.28], B.body, patch);
  p.ellipsoid([0.05, 1.57, 0.35], [0.22, 0.08, 0.22], B.body, patch);
  // Neck, dewlap, head, muzzle, horns and ears.
  p.limb([0, 1.28, -0.78], [0, 1.32, -1.02], 0.3, 0.22, B.neck, coat, light);
  p.ellipsoid([0, 0.98, -0.88], [0.1, 0.18, 0.16], B.neck, dark);
  p.ellipsoid([0, 1.24, -1.2], [0.17, 0.2, 0.28], B.neck, coat, light, [-0.5, 0, 0]);
  p.ellipsoid([0, 1.08, -1.38], [0.15, 0.12, 0.12], B.neck, "#d8b7a0");
  for (const side of [-1, 1]) {
    p.limb([side * 0.12, 1.42, -1.1], [side * 0.3, 1.52, -1.08], 0.045, 0.03, B.neck, "#e8dcc0", "#e8dcc0", 6);
    p.limb([side * 0.3, 1.52, -1.08], [side * 0.36, 1.64, -1.12], 0.03, 0.008, B.neck, "#3a3028", "#3a3028", 6);
    p.ellipsoid([side * 0.21, 1.36, -1.02], [0.09, 0.04, 0.06], B.neck, dark);
  }
  // Tail with a tuft.
  p.limb([0, 1.45, 0.95], [0, 0.85, 1.02], 0.035, 0.025, B.tail, coat);
  p.ellipsoid([0, 0.78, 1.03], [0.06, 0.1, 0.06], B.tail, dark);
  // Legs: shorter and thicker than a horse's, dark hooves.
  HORSE_BONES.slice(4, 8).forEach(([, [x, , z]], k) => {
    const hind = k >= 2;
    p.limb([x * 1.25, 1.05, z], [x * 1.25, 0.56, z], hind ? 0.15 : 0.13, 0.08, B.upper[k], dark, coat);
    p.limb([x * 1.25, 0.58, z], [x * 1.25, 0.1, z], 0.075, 0.06, B.lower[k], dark);
    p.limb([x * 1.25, 0, z - 0.01], [x * 1.25, 0.1, z], 0.085, 0.07, B.lower[k], HOOF, HOOF, 8);
  });
  return p.shape();
}

/// Coats for cattle: brown, black, tan, and white with black patches.
const COW_COATS = [
  { coat: "#6b4226", light: "#81553a", dark: "#4a2d1a", patch: "#6b4226" },
  { coat: "#2a2420", light: "#3a322d", dark: "#171310", patch: "#2a2420" },
  { coat: "#b07a45", light: "#c68f58", dark: "#7f5530", patch: "#e9e1d2" },
  { coat: "#e9e3d8", light: "#f6f2ea", dark: "#bdb4a5", patch: "#26211d" },
];

function personShape(detail) {
  const p = new Parts(detail);
  for (const [side, bone] of [[-1, 3], [1, 4]]) {
    p.limb([side * 0.1, 0.95, 0], [side * 0.11, 0.5, 0], 0.085, 0.065, bone, PANTS);
    p.limb([side * 0.11, 0.5, 0], [side * 0.11, 0.1, 0], 0.062, 0.055, bone, BOOT);
    p.ellipsoid([side * 0.11, 0.06, -0.05], [0.06, 0.05, 0.12], bone, BOOT);
  }
  p.ellipsoid([0, 0.98, 0], [0.17, 0.11, 0.12], 1, PANTS);
  p.ellipsoid([0, 1.22, 0], [0.19, 0.28, 0.13], 2, "shirtDark", "shirt");
  jacket(p, [0, 1.22, 0], 2);
  p.limb([0, 1.47, 0], [0, 1.53, 0], 0.08, 0.075, 2, "scarf");
  p.ellipsoid([0, 1.63, 0], [0.115, 0.13, 0.12], 2, SKIN);
  helmet(p, [0, 1.69, 0.02], 2);
  for (const [side, bone] of [[-1, 5], [1, 6]]) {
    p.limb([side * 0.22, 1.42, 0], [side * 0.25, 1.0, 0], 0.055, 0.045, bone, "shirtDark");
    p.ellipsoid([side * 0.25, 0.97, 0], [0.045, 0.05, 0.045], bone, SKIN);
  }
  return p.shape();
}

// ---- Instances ---------------------------------------------------------------

/// The shapes by level of detail, built on first use (see `buildModels`),
/// and painted once per look and level.
const HORSE = { shape: horseShape, shapes: [], painted: new Map() };
const PERSON = { shape: personShape, shapes: [], painted: new Map() };
const COW = { shape: cowShape, shapes: [], painted: new Map() };

/// `model` (HORSE, PERSON or COW) at detail `level` in the colours of `look`,
/// remembered under `key`. The simplest shape comes with every finer one, for
/// its shadow (`castSimply`): `drawRange` picks the one drawn.
function geometryOf(model, level, look, key) {
  const name = `${level}:${key}`;
  let geo = model.painted.get(name);
  if (!geo) {
    geo = paint(shapeOf(model, level), colorsOf(look));
    model.painted.set(name, geo);
  }
  return geo;
}

/// `model`'s shape at detail `level`, built once, with the simplest one after it.
function shapeOf(model, level) {
  const last = DETAIL.length - 1;
  if (model.shapes[level]) return model.shapes[level];
  const own = model.shape(DETAIL[level]);
  return (model.shapes[level] = level === last ? own : withShadow(own, shapeOf(model, last)));
}

/// Two lists of numbers (Float32Array), one after the other.
function joined(a, b) {
  const out = new Float32Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
}

/// Shape `own` followed by the shape `simple` in the same buffers: drawn as
/// `own`, while `geo.userData.shadow` says where `simple`'s faces are.
function withShadow(own, simple) {
  const geo = new THREE.BufferGeometry();
  for (const [name, a] of Object.entries(own.geo.attributes)) {
    const b = simple.geo.attributes[name];
    const array = new a.array.constructor(a.array.length + b.array.length);
    array.set(a.array);
    array.set(b.array, a.array.length);
    geo.setAttribute(name, new THREE.BufferAttribute(array, a.itemSize, a.normalized));
  }
  const first = own.geo.attributes.position.count;
  const [faces, simpler] = [own.geo.index.array, simple.geo.index.array];
  const index = new Uint16Array(faces.length + simpler.length);
  index.set(faces);
  index.set(simpler.map((i) => i + first), faces.length);
  geo.setIndex(new THREE.BufferAttribute(index, 1));
  geo.setDrawRange(0, faces.length);
  geo.userData.shadow = { start: faces.length, count: simpler.length };
  return { geo, height: joined(own.height, simple.height), light: joined(own.light, simple.light),
    parts: [...own.parts, ...simple.parts] };
}

/// Builds every shape now: each takes longer than a frame has to spare.
export function buildModels() {
  for (const model of [HORSE, PERSON, COW]) DETAIL.forEach((_, i) => shapeOf(model, i));
}

/// Horses, riders and cattle cast their simplest shape's shadow (M33 C): in
/// the soft shadow map it looks the same, for a fraction of the triangles.
/// three.js calls these around drawing a mesh into the shadow map.
function castSimply(_gl, _object, _camera, _shadowCamera, geometry) {
  const { shadow } = geometry.userData;
  if (shadow) geometry.setDrawRange(shadow.start, shadow.count);
}
function drawFully(_gl, _object, _camera, _shadowCamera, geometry) {
  const { shadow } = geometry.userData;
  if (shadow) geometry.setDrawRange(0, shadow.start);
}

/// The colours of a look by the names the shapes use: a pattern's parts in
/// the scarf's colour when the look has it, else in the jacket's.
export function colorsOf(look) {
  const has = (name) => PATTERNS[look.pattern] === name;
  return {
    ...look, sock: look.socks ? SOCK : look.dark,
    shoulders: has("shoulders") ? look.scarf : look.shirt,
    band: has("band") ? look.scarf : look.shirt,
    sash: has("sash") ? look.scarf : look.shirtDark,
    sashTop: has("sash") ? look.scarf : look.shirt,
    helmetStripe: look.stripe ? look.scarf : look.helmet,
  };
}
/// A soft rim of light round horses, riders and cattle (M24 C), so they stand
/// out from the ground behind them: render.js sets its colour by region.
export const rim = { color: { value: new THREE.Color(0.3, 0.3, 0.3) } };
/// The one material of every horse, rider and cow (render.js lets the clouds'
/// shadows fall on it). Where USE_MIRROR is set (graphics.js mirror) the sun
/// gleams on what has a sheen (SHEEN), as much of it as gets there.
export const material = new THREE.MeshLambertMaterial({ vertexColors: true });
material.onBeforeCompile = (shader) => {
  shader.uniforms.rimColor = rim.color;
  shader.vertexShader = shader.vertexShader
    .replace("#include <common>", "#include <common>\n#ifdef USE_MIRROR\nattribute float sheen;\nvarying float vSheen;\n#endif")
    .replace("#include <begin_vertex>", "#include <begin_vertex>\n#ifdef USE_MIRROR\nvSheen = sheen;\n#endif");
  shader.fragmentShader = shader.fragmentShader
    .replace("#include <common>", "#include <common>\nuniform vec3 rimColor;\n#ifdef USE_MIRROR\nvarying float vSheen;\n#endif")
    .replace("#include <envmap_fragment>", `#include <envmap_fragment>
vec3 toEye = normalize( vViewPosition );
float rimFacing = 1.0 - saturate( dot( normal, toEye ) );
outgoingLight += rimColor * rimFacing * rimFacing * rimFacing;
#if defined( USE_MIRROR ) && NUM_DIR_LIGHTS > 0
vec3 sunHere = reflectedLight.directDiffuse / max( diffuseColor.rgb, vec3( 0.01 ) );
float gleam = saturate( dot( normal, normalize( directionalLights[ 0 ].direction + toEye ) ) );
outgoingLight += sunHere * vSheen * pow( gleam, ${SHEEN_SHARP.toFixed(1)} );
#endif`);
};

// Points here follow one bone, or two at a joint. three.js moves each by
// four, weighted, and reads all four matrices from a texture (16 reads a
// point); these read the one (M39 B), and the second only where there is one
// (M39 E). For every skinned material compiled from now on, the one that
// draws the sun's shadows too.
THREE.ShaderChunk.skinbase_vertex = `#ifdef USE_SKINNING
	mat4 boneMatX = getBoneMatrix( skinIndex.x );
	if ( skinWeight.y > 0.0 ) boneMatX = boneMatX * skinWeight.x + getBoneMatrix( skinIndex.y ) * skinWeight.y;
#endif`;
THREE.ShaderChunk.skinnormal_vertex = `#ifdef USE_SKINNING
	objectNormal = ( bindMatrixInverse * ( boneMatX * ( bindMatrix * vec4( objectNormal, 0.0 ) ) ) ).xyz;
#endif`;
THREE.ShaderChunk.skinning_vertex = `#ifdef USE_SKINNING
	transformed = ( bindMatrixInverse * ( boneMatX * ( bindMatrix * vec4( transformed, 1.0 ) ) ) ).xyz;
#endif`;

function skinned(model, look, key, defs) {
  const bones = defs.map(() => new THREE.Bone());
  defs.forEach(([parent, pivot], i) => {
    const base = parent >= 0 ? defs[parent][1] : [0, 0, 0];
    bones[i].position.set(pivot[0] - base[0], pivot[1] - base[1], pivot[2] - base[2]);
    if (parent >= 0) bones[parent].add(bones[i]);
  });
  const mesh = new THREE.SkinnedMesh(geometryOf(model, 0, look, key), material);
  mesh.add(bones[0]);
  mesh.updateMatrixWorld(true);
  mesh.bind(new THREE.Skeleton(bones));
  mesh.boundingSphere = new THREE.Sphere(new THREE.Vector3(0, 1.3, 0), 3);
  mesh.rotation.order = "YXZ";
  mesh.onBeforeShadow = castSimply;
  mesh.onAfterShadow = drawFully;
  mesh.userData.rest = bones.map((b) => b.position.clone());
  mesh.userData.bones = bones;
  Object.assign(mesh.userData, { model, look, key, level: 0 });
  return mesh;
}

/// Gives a horse or person the detail it needs `d` metres ahead of the
/// camera. The bones stay, only the shape on them changes.
export function setDetail(mesh, d) {
  const u = mesh.userData;
  const level = detailAt(d, u.level);
  if (level === u.level) return;
  u.level = level;
  mesh.geometry = geometryOf(u.model, level, u.look, u.key);
}

/// A horse with its rider (hide the rider with `pose.riderless`).
export function createHorse(look) {
  return skinned(HORSE, look, look.key, HORSE_BONES);
}

/// A rider on foot (thrown off, running back, lying stunned).
export function createPerson(look) {
  return skinned(PERSON, look, look.rider, PERSON_BONES);
}

/// One head of cattle in coat `k` (any number: it wraps).
export function createCow(k) {
  const i = ((k % COW_COATS.length) + COW_COATS.length) % COW_COATS.length;
  return skinned(COW, COW_COATS[i], `cow${i}`, HORSE_BONES);
}

/// Poses cattle like a riderless horse (o as for `poseHorse`; it is made
/// riderless, so one object can serve the whole herd).
export function poseCow(mesh, o) {
  o.riderless = true;
  poseHorse(mesh, o);
}

function reset(mesh) {
  const { bones, rest } = mesh.userData;
  for (let i = 0; i < bones.length; i++) {
    bones[i].position.copy(rest[i]);
    bones[i].rotation.set(0, 0, 0);
    bones[i].scale.set(1, 1, 1);
  }
  return bones;
}

// Per gait (walk, trot, canter, gallop): when each leg (front left, front
// right, hind left, hind right) starts its stride, the share of the stride
// spent on the ground, the leg swing (rad) and the knee bend (rad).
const LEG_OFFSETS = [[0.25, 0.75, 0, 0.5], [0, 0.5, 0.5, 0], [0.3, 0.55, 0, 0.3], [0.4, 0.5, 0, 0.1]];
const DUTY = [0.62, 0.5, 0.42, 0.38];
const SWING = [0.3, 0.42, 0.52, 0.62];
const KNEE = [0.7, 1.1, 1.2, 1.4];
// How high (m) the body hops, and how: at a canter and a gallop once a stride,
// softly, slower gaits twice (M33 B; was twice at every gait and 8-10 cm, with a
// sharp turn at the bottom: 13 a second at a gallop, which looked like trembling).
const BOUNCE = [0.02, 0.04, 0.06, 0.07];

/// How far up its hop (0-1) a horse is in gait `g` at `phase` (rad).
export function hopOf(g, phase) {
  return (1 - Math.cos(g >= 2 ? phase : phase * 2)) / 2;
}

/// The legs (0-3: front left, front right, hind left, hind right) that come
/// down between `from` and `to` (rad, a stride is 2π) in gait `g`.
export function landings(g, from, to) {
  const strides = (phase, k) => Math.floor(phase / (Math.PI * 2) + LEG_OFFSETS[g][k]);
  return [0, 1, 2, 3].filter((k) => strides(to, k) > strides(from, k));
}

/// Where leg k comes down in gait `g`: [m ahead of the horse's middle, m to
/// its right].
export function hoofAt(g, k) {
  const [x, y, z] = HORSE_BONES[B.upper[k]][1];
  return [-z + Math.sin(SWING[g]) * y, x];
}

const ROCK = [0, 0.01, 0.06, 0.05];
const CROUCH = [0.05, 0.12, 0.3, 0.45];

/// In a full turn (M41 A): how far the horse turns its neck, the rider their
/// chest, and how much more than the horse the rider leans (rad: 11°, 8°, 5°).
const NECK_TURN = 0.2;
const TORSO_TURN = 0.14;
const RIDER_LEAN = 0.087;

/// Poses a horse mesh. o: { phase (rad, one stride = 2π), gait (0-3),
/// speed (m/s), tuck (0-1, legs folded in the air), rear (0-1),
/// kick (0-1), kickSide (-1/+1), horseKick (the horse does the kick: a
/// Thunder Kick), riderless, turn (-1 left to 1 right: how hard its rider
/// steers), time (s) }
export function poseHorse(mesh, o) {
  const bones = reset(mesh);
  const g = o.gait;
  const cycle = o.phase / (Math.PI * 2);
  const tuck = o.tuck ?? 0;
  const rear = o.rear ?? 0;
  const s1 = Math.sin(o.phase);
  const body = bones[B.body];
  const hop = hopOf(g, o.phase) * BOUNCE[g];
  body.position.y += hop * (1 - tuck) + rear * 0.4;
  body.rotation.x = s1 * ROCK[g] * (1 - tuck) + rear * 0.75;
  // It looks where it turns, before its body follows (M41 A).
  const turn = o.turn ?? 0;
  bones[B.neck].rotation.y = -turn * NECK_TURN;
  bones[B.neck].rotation.x = -s1 * [0.04, 0.05, 0.12, 0.14][g] - (g >= 2 ? 0.12 : 0) + rear * 0.3;
  // The tail lifts and streams with speed, bounces with the stride and
  // flicks now and then (M24 C).
  const tail = bones[B.tail];
  const pace = Math.min(1, (o.speed ?? 0) / 20);
  tail.rotation.x = -[0.15, 0.25, 0.5, 0.75][g] - pace * 0.25 - tuck * 0.4 + Math.sin(o.phase * 2 + 1) * 0.07 * pace;
  tail.rotation.z = Math.sin(o.phase * 0.5) * 0.15 + Math.sin((o.time ?? 0) * 6.3) * Math.sin((o.time ?? 0) * 0.9) * 0.1 * pace;
  // The long hair follows a moment late: hanging in a curve when slow,
  // streaming and rippling at speed, swung more by a strong wind (M26 E).
  const time = o.time ?? 0;
  const gust = o.wind ?? 1;
  const hair = bones[B.tailHair];
  hair.rotation.x = 0.3 * (1 - pace) + Math.sin(o.phase * 2 - 0.8) * 0.12 * pace;
  hair.rotation.z = Math.sin(o.phase * 0.5 - 0.6) * 0.12 +
    Math.sin(time * 6.3 - 0.9) * Math.sin(time * 0.9) * (0.15 * pace + 0.04 * gust);
  // The mane swings out from the crest with the stride and flutters in the
  // wind of the gallop.
  const flutter = Math.sin(time * 7.3) * 0.6 + Math.sin(time * 12.1 + 1) * 0.4;
  bones[B.mane].quaternion.setFromAxisAngle(CREST_AXIS,
    -(pace * 0.35 + hop * 2 + flutter * (0.05 + 0.12 * pace) * (0.6 + 0.4 * gust)));

  for (let k = 0; k < 4; k++) {
    const t = (((cycle + LEG_OFFSETS[g][k]) % 1) + 1) % 1;
    let swing;
    let knee = 0;
    if (t < DUTY[g]) {
      swing = SWING[g] * (1 - (2 * t) / DUTY[g]);
    } else {
      const u = (t - DUTY[g]) / (1 - DUTY[g]);
      swing = SWING[g] * (-1 + 2 * u * u * (3 - 2 * u));
      knee = Math.sin(Math.PI * u) * KNEE[g];
    }
    const front = k < 2;
    // Folded up in the air.
    swing += ((front ? 0.7 : 0.5) - swing) * tuck;
    knee += ((front ? 1.8 : 1.4) - knee) * tuck;
    if (rear > 0) {
      if (front) {
        swing += (1.2 + Math.sin(o.time * 9 + k * 2) * 0.35 - swing) * rear;
        knee += (1.5 - knee) * rear;
      } else {
        swing -= 0.75 * rear;
      }
    }
    bones[B.upper[k]].rotation.x = swing;
    bones[B.lower[k]].rotation.x = -knee;
  }

  const kick = o.kick ?? 0;
  const side = o.kickSide ?? 0;
  const horseKick = o.horseKick && kick > 0;
  if (horseKick) {
    // The rump swings toward the target and comes up, and the hind leg on
    // that side lashes out sideways and back, straight.
    body.rotation.y = side * kick * 0.3;
    body.rotation.x -= kick * 0.18;
    const hind = side > 0 ? 3 : 2;
    const upper = bones[B.upper[hind]];
    upper.rotation.z = side * kick * 1.25;
    upper.rotation.x += (-0.55 - upper.rotation.x) * kick;
    bones[B.lower[hind]].rotation.x *= 1 - kick;
    // The other hind leg braces under the horse.
    bones[B.upper[5 - hind]].rotation.z = -side * kick * 0.15;
    tail.rotation.x -= kick * 0.5;
  }

  if (o.riderless) {
    bones[B.rider].scale.set(0, 0, 0);
    return;
  }
  bones[B.torso].rotation.x = -CROUCH[g];
  // The rider leans into the turn, more than the horse, and looks there.
  bones[B.torso].rotation.y = -turn * TORSO_TURN;
  bones[B.rider].rotation.z = -turn * RIDER_LEAN;
  if (horseKick) {
    // The rider just holds on, leaning away from the kick.
    bones[B.rider].rotation.z -= side * kick * 0.12;
  } else if (kick > 0) {
    bones[B.rider].rotation.z += side * kick * 0.25;
    const leg = bones[o.kickSide > 0 ? B.legR : B.legL];
    leg.rotation.z = o.kickSide * kick * 1.35;
    leg.rotation.x = -kick * 0.3;
  }
  const wind = Math.min(1, o.speed / 20);
  bones[B.scarf].rotation.x = (1 - wind) * 1.1 + Math.sin(o.time * 11) * (0.05 + wind * 0.12);
  bones[B.scarf].rotation.y = Math.sin(o.time * 7) * 0.15 * wind;
}

/// Poses a person mesh. o: { phase (rad, running stride), mode: "run" |
/// "lie" | "tumble", spin (rad) }
export function posePerson(mesh, o) {
  const bones = reset(mesh);
  const [, hips, torso, legL, legR, armL, armR] = bones;
  if (o.mode === "run") {
    const s = Math.sin(o.phase);
    hips.position.y += Math.abs(Math.cos(o.phase)) * 0.06;
    torso.rotation.x = -0.25;
    legL.rotation.x = s * 0.8;
    legR.rotation.x = -s * 0.8;
    armL.rotation.x = -s * 0.7;
    armR.rotation.x = s * 0.7;
    armL.rotation.z = -0.1;
    armR.rotation.z = 0.1;
    return;
  }
  legL.rotation.z = -0.25;
  legR.rotation.z = 0.25;
  armL.rotation.z = -1.2;
  armR.rotation.z = 1.2;
  if (o.mode === "lie") {
    // Face down across the road, head forward.
    hips.position.y = 0.16;
    hips.rotation.x = -Math.PI / 2;
  } else {
    // Cartwheeling off the horse.
    hips.position.y = 0.7;
    hips.rotation.z = o.spin;
  }
}
