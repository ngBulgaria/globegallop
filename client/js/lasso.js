// The lasso in the 3D world: a loop spinning at the end of a rope from its
// thrower's hand. Whom it goes at and whether it catches them is decided in
// shared (magic.rs, sim/magic.rs); here it is only drawn, the same for
// riding, watching, the broadcast and a past race watched again. It goes by
// the game's time, so it stands still when that does and keeps up when a
// replay runs faster.

import * as THREE from "../vendor/three/three.module.js";

const { lerp, clamp } = THREE.MathUtils;

const ENTITY_LASSO = 3; // its kind in Game.entities()
/// How fast it flies (m/s), as `LASSO_SPEED` in shared/src/tuning.rs: it is
/// moved on by it between the game's ticks, for one tick and a bit at most.
const LASSO_SPEED = 90;
const AHEAD = 0.06; // s
const LOOP_UP = 1.9; // m above the road, about a rider's chest
const HAND_UP = 2.2; // m above the horse's feet: a raised hand in the saddle
const HAND_SIDE = 0.35;
const FALLEN_UP = 0.6; // the hand of a thrower who is down
const UNSEEN = 40; // m of rope drawn when the thrower is out of view
export const PULL_BACK = 0.3; // s to pull it back to the hand

/// The loop: its radius (m), how far it leans as it spins, how fast (rad/s).
const LOOP = 0.6;
const LEAN = 0.35;
const SPIN = 14;
/// The rope: half its width (m), and how many points it runs through.
export const ROPE_HALF = 0.03;
export const ROPE_POINTS = 24;
/// Far off both are drawn thicker, or they would be too thin to see: the rope
/// this much of its distance (about 2 pixels on a phone), the loop up to twice
/// its size, from LOOP_NEAR m on.
const ROPE_FAR = 0.0012;
const LOOP_NEAR = 50;

/// What every lasso shares (made on first use).
let shared = null;

/// `loop`, lying flat in the air with the knot its rope is tied to, `spinning`
/// (what turns in it), and `rope` (see stretchRope), its geometry its own.
function lassoMesh() {
  shared ??= {
    ring: new THREE.TorusGeometry(LOOP, 0.035, 6, 24).rotateX(Math.PI / 2),
    knot: new THREE.SphereGeometry(0.08, 8, 6).translate(0, 0, LOOP),
    material: new THREE.MeshLambertMaterial({ color: 0xc8a064, side: THREE.DoubleSide }),
  };
  const { ring, knot, material } = shared;
  const spinning = new THREE.Group();
  spinning.rotation.order = "YXZ"; // leaning first, then round
  spinning.rotation.x = LEAN;
  spinning.add(new THREE.Mesh(ring, material), new THREE.Mesh(knot, material));
  const loop = new THREE.Group();
  loop.add(spinning);

  // Two flat strips along the rope, crossed, so it shows from every side.
  const g = new THREE.BufferGeometry();
  const up = new Float32Array(ROPE_POINTS * 4 * 3);
  for (let k = 1; k < up.length; k += 3) up[k] = 1;
  g.setAttribute("position", new THREE.BufferAttribute(new Float32Array(up.length), 3).setUsage(THREE.DynamicDrawUsage));
  g.setAttribute("normal", new THREE.BufferAttribute(up, 3));
  const index = [];
  for (let k = 0; k < ROPE_POINTS - 1; k++) {
    for (const a of [k * 4, k * 4 + 2]) index.push(a, a + 1, a + 5, a, a + 5, a + 4);
  }
  g.setIndex(index);
  const rope = new THREE.Mesh(g, material);
  rope.frustumCulled = false; // its shape changes every frame
  return { loop, spinning, rope };
}

/// Runs `rope` through `at(u)`, u from 0 (the hand) to 1 (the loop): places
/// from the camera with the road's heading there ({ x, y, z, th }).
function stretchRope(rope, at) {
  const to = rope.geometry.attributes.position;
  for (let k = 0; k < ROPE_POINTS; k++) {
    const p = at(k / (ROPE_POINTS - 1));
    const half = Math.max(ROPE_HALF, Math.hypot(p.x, p.z) * ROPE_FAR);
    const x = Math.cos(p.th) * half;
    const z = Math.sin(p.th) * half;
    to.setXYZ(k * 4, p.x - x, p.y, p.z - z);
    to.setXYZ(k * 4 + 1, p.x + x, p.y, p.z + z);
    to.setXYZ(k * 4 + 2, p.x, p.y - half, p.z);
    to.setXYZ(k * 4 + 3, p.x, p.y + half, p.z);
  }
  to.needsUpdate = true;
}

/// Every lasso in the air, and those being pulled back.
export class Lassos {
  constructor(scene) {
    this.scene = scene;
    this.time = 0; // the game's, in s, from any start
    // Entity id -> its meshes, owner, s and x as last told, `at` (when s last
    // changed), drawnS, endedAt (null while it flies).
    this.all = new Map();
  }

  /// Puts one in the scene, hidden, so its shaders can be built before the
  /// first is seen.
  warmUp() {
    const { loop, rope } = lassoMesh();
    loop.visible = rope.visible = false;
    this.scene.add(loop, rope);
  }

  /// Draws the lassos among `entities`, thrown by `riders`; `dt`: seconds of
  /// the game since the last frame. `world` (the renderer) has at, placeObject,
  /// blob and riders.leanOf. Where one ends (a catch, a miss or a shield) it is pulled back.
  draw(entities, riders, dt, world) {
    this.time += dt;
    const flying = new Set();
    for (const e of entities) {
      if (e.kind !== ENTITY_LASSO) continue;
      flying.add(e.id);
      let l = this.all.get(e.id);
      if (!l) {
        l = { ...lassoMesh(), owner: e.owner, s: e.s, x: e.x, at: this.time, endedAt: null };
        this.scene.add(l.loop, l.rope);
        this.all.set(e.id, l);
      }
      if (e.s !== l.s) Object.assign(l, { s: e.s, x: e.x, at: this.time });
      l.drawnS = l.s + LASSO_SPEED * Math.min(this.time - l.at, AHEAD);
    }
    for (const [id, l] of this.all) {
      if (!flying.has(id)) l.endedAt ??= this.time;
      const back = l.endedAt === null ? 0 : (this.time - l.endedAt) / PULL_BACK;
      if (back >= 1) this.drop(id);
      else this.place(l, riders.find((r) => r.id === l.owner), back, world);
    }
  }

  /// One lasso, thrown by `rider` (undefined: out of view, its rope comes from
  /// behind), `back` (0-1) of the way back to the hand.
  place(l, rider, back, world) {
    const aside = rider && HAND_SIDE + Math.sin(world.riders.leanOf(rider.id)) * HAND_UP;
    const hand = rider
      ? { s: rider.s, x: rider.x + aside, up: rider.mounted ? rider.height + HAND_UP : FALLEN_UP }
      : { s: l.drawnS - UNSEEN, x: l.x, up: LOOP_UP };
    const s = lerp(l.drawnS, hand.s, back);
    const x = lerp(l.x, hand.x, back);
    const up = lerp(LOOP_UP, hand.up, back);
    l.spinning.rotation.y = (this.time * SPIN) % (Math.PI * 2);
    const p = world.placeObject(l.loop, s, x, up);
    l.loop.scale.setScalar(clamp(Math.hypot(p.x, p.z) / LOOP_NEAR, 1, 2));
    world.blob(s, x, 0.5, 0.5);
    // The rope sags in the middle, more the longer it is, and ripples.
    const sag = Math.min(0.9, Math.max(0, s - hand.s) * 0.03);
    stretchRope(l.rope, (u) => {
      const middle = 4 * u * (1 - u);
      const ripple = Math.sin(u * 14 - this.time * 18) * 0.08;
      return world.at(lerp(hand.s, s, u), lerp(hand.x, x, u), lerp(hand.up, up, u) + (ripple - sag) * middle);
    });
  }

  drop(id) {
    const { loop, rope } = this.all.get(id);
    this.scene.remove(loop, rope);
    rope.geometry.dispose();
    this.all.delete(id);
  }

  /// None left: we are somewhere else.
  clear() {
    for (const id of [...this.all.keys()]) this.drop(id);
  }
}
