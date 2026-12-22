// Effects in the 3D world (M39 D): explosions, rocket smoke and the puffs of
// landings and hits, all made of soft particles (dust.js); the bubble round a
// shielded rider and the bolts round one with a Thunder Kick ready. They
// stand where they happen: behind riders in front of them, and in the fog.

import * as THREE from "../vendor/three/three.module.js";
import { hash } from "./track.js";

// Colours are linear; over 1 they are brighter than white paper in the sun,
// so they shine (and glow on High); far over 1 they turn pale.
const FLASH = [5, 4, 2];
const FIRE = [1.8, 0.5, 0.04];
const EMBER = [0.5, 0.07, 0.02];
const SPARK = [2.6, 1.3, 0.25];
const SOOT = [0.09, 0.08, 0.075];
const SMOKE = [0.3, 0.28, 0.26];

const spread = (n) => (Math.random() - 0.5) * 2 * n;

/// Any way in space, `up` more upward (x, y, z; length about 1).
function anyWay(up = 0) {
  const a = Math.random() * Math.PI * 2;
  const y = Math.random() * 2 - 1;
  const r = Math.sqrt(1 - y * y);
  return [Math.cos(a) * r, y + up, Math.sin(a) * r];
}

/// A Fire Rocket's explosion at p (x, y, z from the camera's origin
/// `origin`): a flash, a ball of fire that burns out dark, sparks flying and
/// falling, and smoke that rises. `share` (0-1): how much of it is drawn.
export function explode(dust, origin, p, share = 1) {
  dust.add(origin, p.x, p.y, p.z, 0, 0, 0, 3.4, 0.16, FLASH, { opacity: 1, rise: 0, grow: 1.3 });
  const many = (n, make) => {
    for (let k = 0; k < Math.ceil(n * share); k++) make();
  };
  const fly = (speed, up, size, life, color, more) => {
    const [x, y, z] = anyWay(up);
    dust.add(origin, p.x + x * 0.2, p.y + y * 0.2, p.z + z * 0.2, x * speed, y * speed, z * speed, size, life, color, more);
  };
  many(8, () => fly(1.5 + Math.random(), 0.5, 1.2 + Math.random() * 0.6, 0.9 + Math.random() * 0.6, SOOT,
    { opacity: 0.55, rise: 1.3, grow: 2 }));
  many(12, () => fly(3 + Math.random() * 3.5, 0.2, 1.1 + Math.random() * 0.6, 0.3 + Math.random() * 0.25, FIRE,
    { end: EMBER, opacity: 0.95, rise: 0.8, grow: 1.5 }));
  many(12, () => fly(9 + Math.random() * 7, 0.4, 0.13, 0.4 + Math.random() * 0.35, SPARK,
    { end: FIRE, opacity: 1, rise: -2.5, grow: 0.5 }));
}

/// One puff of a Fire Rocket's smoke trail at p.
export function trail(dust, origin, p) {
  dust.add(origin, p.x, p.y, p.z, spread(0.3), spread(0.3), spread(0.3), 0.3, 0.6, SMOKE,
    { opacity: 0.5, rise: 0.4, grow: 2.6 });
}

/// The puffs where somebody lands, falls or is hit, a ring of them going out
/// along the ground from p: `size` about its reach in m, `color` the
/// ground's; `wet`: splashes, thrown up and gone sooner. `n` of them.
export function burst(dust, origin, p, size, life, color, { wet = false, n = 9 } = {}) {
  const from = Math.random() * Math.PI * 2;
  for (let k = 0; k < n; k++) {
    const a = from + ((k + Math.random() * 0.5) / n) * Math.PI * 2;
    const out = (1.6 + Math.random() * 1.4) * size;
    const [x, z] = [Math.cos(a), Math.sin(a)];
    dust.add(origin, p.x + x * 0.3 * size, p.y + 0.2, p.z + z * 0.3 * size, x * out, (wet ? 3 : 0.9) * (0.6 + Math.random() * 0.8),
      z * out, (wet ? 0.35 : 0.75) * size * (0.8 + Math.random() * 0.4), life * (wet ? 0.6 : 1) * (0.8 + Math.random() * 0.4), color,
      { opacity: 0.6, rise: wet ? -2 : 0.35, grow: 1.7 });
  }
}

/// How often the bolts jump, and how many ways they can look.
const FLICKER = 14; // 1/s
const BOLTS = 4;
const BOLT_COLOR = [2.2, 1.6, 0.15];
/// The bubble's radii (m: across, up, along the horse) and its middle.
const BUBBLE = [1.2, 1.55, 1.75];
export const BUBBLE_UP = 1.35;

/// Bubbles and bolts round riders: as many as are asked for each frame.
export class Auras {
  constructor(scene) {
    this.scene = scene;
    this.clock = { value: 0 };
    this.bubble = { shape: new THREE.SphereGeometry(1, 28, 18), material: bubbleMaterial(this.clock), pool: [], used: 0 };
    this.bolts = { shapes: Array.from({ length: BOLTS }, (_, k) => boltGeometry(k)),
      material: new THREE.MeshBasicMaterial({ color: new THREE.Color(...BOLT_COLOR), side: THREE.DoubleSide }), pool: [], used: 0 };
  }

  /// Puts a bubble and bolts in the scene, hidden, so their shaders can be
  /// built before the first is seen.
  warmUp() {
    this.begin(0);
    this.shield();
    this.sparks(0);
    this.begin(0);
    this.end();
  }

  /// A new frame at `now` (s): nothing asked for yet.
  begin(now) {
    this.clock.value = now % 3600;
    this.bubble.used = this.bolts.used = 0;
  }

  take(kind, shape) {
    let mesh = kind.pool[kind.used];
    if (!mesh) {
      mesh = new THREE.Mesh(shape, kind.material);
      mesh.renderOrder = 3; // over dust, under rain
      this.scene.add(mesh);
      kind.pool.push(mesh);
    }
    kind.used++;
    mesh.geometry = shape;
    mesh.visible = true;
    return mesh;
  }

  /// A shielded rider's bubble, to be put BUBBLE_UP m above the horse's feet.
  shield() {
    const mesh = this.take(this.bubble, this.bubble.shape);
    const pulse = 1 + Math.sin(this.clock.value * 6) * 0.025;
    mesh.scale.set(BUBBLE[0] * pulse, BUBBLE[1] * pulse, BUBBLE[2] * pulse);
    return mesh;
  }

  /// The bolts round rider `id`, to be put at the horse's feet, turned by the
  /// `yaw` this returns with them: they jump about.
  sparks(id) {
    const jump = hash(Math.floor(this.clock.value * FLICKER) * 131 + id);
    return { mesh: this.take(this.bolts, this.bolts.shapes[jump % BOLTS]), yaw: ((jump >>> 8) % 628) / 100 };
  }

  /// Hides what nobody asked for this frame.
  end() {
    for (const { pool, used } of [this.bubble, this.bolts]) {
      for (let k = used; k < pool.length; k++) pool[k].visible = false;
    }
  }
}

/// The bubble: clear in the middle, bright at its outline, with soft bands
/// running up it.
function bubbleMaterial(clock) {
  return new THREE.ShaderMaterial({
    uniforms: { ...THREE.UniformsUtils.clone(THREE.UniformsLib.fog), clock },
    fog: true, transparent: true, depthWrite: false,
    vertexShader: `
      varying vec3 vNormalTo;
      varying vec3 vToCamera;
      varying vec3 vAt;
      #include <fog_pars_vertex>
      void main() {
        vAt = position;
        vec4 mvPosition = modelViewMatrix * vec4(position, 1.0);
        vNormalTo = normalMatrix * normal;
        vToCamera = -mvPosition.xyz;
        gl_Position = projectionMatrix * mvPosition;
        #include <fog_vertex>
      }`,
    fragmentShader: `
      uniform float clock;
      varying vec3 vNormalTo;
      varying vec3 vToCamera;
      varying vec3 vAt;
      #include <fog_pars_fragment>
      void main() {
        float edge = 1.0 - abs(dot(normalize(vNormalTo), normalize(vToCamera)));
        float bands = 0.5 + 0.5 * sin(vAt.y * 8.0 - clock * 5.0 + 1.5 * sin(vAt.x * 4.0 + clock * 2.0));
        float a = 0.05 + 0.12 * bands * (0.3 + edge) + 0.75 * edge * edge * edge;
        gl_FragColor = vec4(mix(vec3(0.28, 0.6, 1.0), vec3(0.6, 1.0, 1.5), edge), a);
        #include <tonemapping_fragment>
        #include <colorspace_fragment>
        #include <fog_fragment>
      }`,
  });
}

/// Three little lightning bolts round a rider (the `k`-th way they can look),
/// each a jagged line of flat pieces, two crossed at right angles so it
/// shows from every side.
function boltGeometry(k) {
  const pos = [];
  const thick = 0.025;
  const piece = (a, b) => {
    for (const [x, z] of [[thick, 0], [0, thick]]) {
      const [p, q, r, s] = [[a[0] - x, a[1], a[2] - z], [a[0] + x, a[1], a[2] + z], [b[0] + x, b[1], b[2] + z],
        [b[0] - x, b[1], b[2] - z]];
      pos.push(...p, ...q, ...r, ...p, ...r, ...s);
    }
  };
  for (let bolt = 0; bolt < 3; bolt++) {
    const u = (n) => (hash(k * 97 + bolt * 13 + n) % 1000) / 1000;
    const a = ((bolt + u(0) * 0.7) / 3) * Math.PI * 2;
    const out = 0.75 + u(1) * 0.35;
    let at = [Math.cos(a) * out, 0.8 + u(2) * 1.4, Math.sin(a) * out];
    for (let j = 0; j < 4; j++) {
      const next = [at[0] + Math.cos(a) * 0.12 + (u(3 + j) - 0.5) * 0.3, at[1] + (j % 2 ? 0.1 : -0.26),
        at[2] + Math.sin(a) * 0.12 + (u(8 + j) - 0.5) * 0.3];
      piece(at, next);
      at = next;
    }
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.computeBoundingSphere();
  return g;
}
