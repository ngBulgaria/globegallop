// Soft 3D particles: hoof dust (M26 E), landings and hits
// (effects.js, M39 D), drawn by the graphics chip: one points mesh with a
// ring of slots. A puff is written once into its slot (where,
// how fast, when, how big, what colour); the shader moves, grows and fades
// it from then on (toward the colour it ends in), so nothing is done for it on the processor after that.
//
// Positions are kept against an anchor in the world, not the camera's
// moving origin, so puffs stay where they were kicked up; when the camera
// gets far from the anchor, the anchor moves and the live puffs with it.

import * as THREE from "../vendor/three/three.module.js";

export const DUST_SLOTS = 512;
const REANCHOR = 1000; // m from the anchor before it moves
const DRAG = 3; // 1/s: how fast a puff's own speed dies away
const PLAIN = { opacity: 0.5, rise: 0.25, grow: 1.4 }; // hoof dust: see `add`

/// Moves the anchor of `ring` (a Dust, or Prints) to the camera's origin
/// `origin` when that has got far away, and its places (`at`: x, y, z, ...
/// a slot) with it.
export function keepNear(ring, origin) {
  ring.anchor ??= { x: origin.x, z: origin.z };
  const dx = ring.anchor.x - origin.x;
  const dz = ring.anchor.z - origin.z;
  if (Math.abs(dx) < REANCHOR && Math.abs(dz) < REANCHOR) return;
  const { array, itemSize } = ring.at;
  for (let k = 0; k < array.length; k += itemSize) {
    array[k] += dx;
    array[k + 2] += dz;
  }
  ring.anchor = { x: origin.x, z: origin.z };
  ring.dirty = true;
}

/// The colour of splashes on a wet road (linear).
export const SPLASH = [0.55, 0.63, 0.73];

export class Dust {
  constructor(scene) {
    const n = DUST_SLOTS;
    const g = new THREE.BufferGeometry();
    const attr = (name, size) => {
      const a = new THREE.BufferAttribute(new Float32Array(n * size), size);
      a.setUsage(THREE.DynamicDrawUsage);
      g.setAttribute(name, a);
      return a;
    };
    this.at = attr("position", 3);
    this.speed = attr("velocity", 3);
    this.born = attr("born", 1);
    this.life = attr("life", 1);
    this.size = attr("size", 1);
    this.tint = attr("tint", 3);
    this.end = attr("tintEnd", 3);
    this.style = attr("style", 3); // opacity, rise, grow
    this.born.array.fill(-1e6);
    this.life.array.fill(1);
    this.uniforms = {
      ...THREE.UniformsUtils.clone(THREE.UniformsLib.fog),
      now: { value: 0 },
      shift: { value: new THREE.Vector3() },
      perMetre: { value: 500 },
    };
    const f = (v) => v.toFixed(3);
    const material = new THREE.ShaderMaterial({
      uniforms: this.uniforms,
      fog: true,
      transparent: true,
      depthWrite: false,
      vertexShader: `
        attribute vec3 velocity;
        attribute float born;
        attribute float life;
        attribute float size;
        attribute vec3 tint;
        attribute vec3 tintEnd;
        attribute vec3 style;
        uniform float now;
        uniform vec3 shift;
        uniform float perMetre;
        varying vec4 vColor;
        varying float vTurn;
        #include <fog_pars_vertex>
        void main() {
          float age = now - born;
          float t = age / life;
          if (t < 0.0 || t > 1.0) {
            gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
            gl_PointSize = 0.0;
            return;
          }
          vec3 p = position + shift + velocity * (1.0 - exp(-${f(DRAG)} * age)) / ${f(DRAG)};
          p.y += style.y * age;
          vec4 mvPosition = modelViewMatrix * vec4(p, 1.0);
          gl_Position = projectionMatrix * mvPosition;
          gl_PointSize = size * (1.0 + (style.z - 1.0) * t) * perMetre / max(-mvPosition.z, 0.5);
          vColor = vec4(mix(tint, tintEnd, t), (1.0 - t) * min(1.0, t * 8.0) * style.x);
          vTurn = float(gl_VertexID) * 2.4;
          #include <fog_vertex>
        }`,
      fragmentShader: `
        varying vec4 vColor;
        varying float vTurn;
        #include <fog_pars_fragment>
        void main() {
          vec2 c = gl_PointCoord - 0.5;
          float r = length(c) * 2.0;
          // A soft round puff, a little lumpy, each in its own way.
          float way = atan(c.y, c.x);
          float lump = 0.9 + 0.06 * sin(way * 2.0 + vTurn) + 0.04 * sin(way * 3.0 - vTurn * 1.7);
          float a = (1.0 - smoothstep(0.15, 1.0, r / lump)) * vColor.a;
          if (a < 0.01) discard;
          gl_FragColor = vec4(vColor.rgb, a);
          #include <tonemapping_fragment>
          #include <colorspace_fragment>
          #include <fog_fragment>
        }`,
    });
    this.points = new THREE.Points(g, material);
    this.points.frustumCulled = false;
    this.points.renderOrder = 2;
    scene.add(this.points);
    this.next = 0;
    this.anchor = null; // { x, z } in the world
    this.dirty = false;
  }

  /// Puffs alive now (for the cap on how many).
  live() {
    const now = this.uniforms.now.value;
    let n = 0;
    for (let k = 0; k < DUST_SLOTS; k++) if (now - this.born.array[k] < this.life.array[k]) n++;
    return n;
  }

  /// A puff at (x, y, z) relative to the camera's origin `origin` (world x,
  /// z), moving at (vx, vy, vz) m/s at first, `size` m across, living `life`
  /// s, in colour [r, g, b] (linear). And if it isn't like hoof dust: the
  /// colour it has at its `end`, its `opacity` (0-1), how fast it drifts up
  /// all the time (`rise`, m/s; below 0 it falls), how many times as big it
  /// gets (`grow`).
  add(origin, x, y, z, vx, vy, vz, size, life, color, more = {}) {
    keepNear(this, origin);
    const k = this.next;
    this.next = (k + 1) % DUST_SLOTS;
    this.at.array.set([x + origin.x - this.anchor.x, y, z + origin.z - this.anchor.z], k * 3);
    this.speed.array.set([vx, vy, vz], k * 3);
    this.born.array[k] = this.uniforms.now.value;
    this.life.array[k] = life;
    this.size.array[k] = size;
    this.tint.array.set(color, k * 3);
    this.end.array.set(more.end ?? color, k * 3);
    const { opacity, rise, grow } = { ...PLAIN, ...more };
    this.style.array.set([opacity, rise, grow], k * 3);
    this.dirty = true;
  }

  /// All puffs gone at once (another world).
  clear() {
    this.born.array.fill(-1e6);
    this.dirty = true;
  }

  /// Moves time on by `dt` s for a camera whose origin is at `origin`.
  update(origin, dt, perMetre) {
    this.uniforms.now.value += dt;
    this.uniforms.perMetre.value = perMetre;
    keepNear(this, origin);
    this.uniforms.shift.value.set(this.anchor.x - origin.x, 0, this.anchor.z - origin.z);
    if (this.dirty) {
      for (const a of [this.at, this.speed, this.born, this.life, this.size, this.tint, this.end, this.style]) a.needsUpdate = true;
      this.dirty = false;
    }
  }

  dispose() {
    this.points.removeFromParent();
    this.points.geometry.dispose();
    this.points.material.dispose();
  }
}
