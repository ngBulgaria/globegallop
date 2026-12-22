// Hoof prints (M39 E): pressed into snow, sand and mud where a hoof comes
// down, gone again after a few seconds. One mesh with a ring of slots, like
// the dust (dust.js): a print is written once into its slot, the shader
// lays it on the road and fades it.

import * as THREE from "../vendor/three/three.module.js";
import { keepNear } from "./dust.js";

export const PRINT_SLOTS = 1024;
/// What a print is pressed into.
export const IN_SNOW = 0;
export const IN_SAND = 1;
export const IN_MUD = 2;
export const PRINT_LIFE = 7; // s
const PRINT_GONE = 45; // m from the camera: too small to see from there on
const SIZE = [0.12, 0.14]; // m: half as wide and half as long as a print
const LIFT = 0.035; // m above the road
// Colours (linear) of the pressed ground, per kind, and how much it covers.
const COLORS = [[0.1, 0.14, 0.27], [0.07, 0.035, 0.012], [0.02, 0.013, 0.008]];
const COVER = [0.62, 0.62, 0.75];

export class Prints {
  constructor(scene) {
    const g = new THREE.InstancedBufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute([-1, 0, -1, 1, 0, -1, 1, 0, 1, -1, 0, 1], 3));
    g.setIndex([0, 2, 1, 0, 3, 2]);
    const attr = (name) => {
      const a = new THREE.InstancedBufferAttribute(new Float32Array(PRINT_SLOTS * 4), 4);
      a.setUsage(THREE.DynamicDrawUsage);
      g.setAttribute(name, a);
      return a;
    };
    this.at = attr("at"); // x, y, z from the anchor, when it was made
    this.way = attr("way"); // the way the horse went (x, y, z; length 1), what it is in
    for (let k = 0; k < PRINT_SLOTS; k++) this.at.array[k * 4 + 3] = -1e6;
    this.uniforms = {
      ...THREE.UniformsUtils.clone(THREE.UniformsLib.fog),
      now: { value: 0 },
      shift: { value: new THREE.Vector3() },
    };
    const f = (v) => v.toFixed(3);
    const pick = (list) => `kind < 0.5 ? ${list[0]} : kind < 1.5 ? ${list[1]} : ${list[2]}`;
    const material = new THREE.ShaderMaterial({
      uniforms: this.uniforms, fog: true, transparent: true, depthWrite: false,
      polygonOffset: true, polygonOffsetFactor: -3, polygonOffsetUnits: -3,
      vertexShader: `
        attribute vec4 at;
        attribute vec4 way;
        uniform float now;
        uniform vec3 shift;
        varying vec2 vAt;
        varying vec4 vColor;
        #include <fog_pars_vertex>
        void main() {
          float t = (now - at.w) / ${f(PRINT_LIFE)};
          vec3 middle = at.xyz + shift;
          float far = distance(middle, cameraPosition);
          if (t < 0.0 || t > 1.0 || far > ${f(PRINT_GONE)}) {
            gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
            return;
          }
          vec3 right = normalize(vec3(-way.z, 0.0, way.x));
          vec3 p = middle + right * position.x * ${f(SIZE[0])} + way.xyz * -position.z * ${f(SIZE[1])};
          vec4 mvPosition = modelViewMatrix * vec4(p, 1.0);
          gl_Position = projectionMatrix * mvPosition;
          vAt = vec2(position.x, -position.z);
          float kind = way.w;
          vec3 color = ${pick(COLORS.map((c) => `vec3(${c.map(f)})`))};
          float cover = ${pick(COVER.map(f))};
          vColor = vec4(color, cover * (1.0 - smoothstep(0.4, 1.0, t)) * (1.0 - smoothstep(0.6, 1.0, far / ${f(PRINT_GONE)})));
          #include <fog_vertex>
        }`,
      // A hoof: the wall's horseshoe pressed deep, open at the heel, the
      // sole inside it less.
      fragmentShader: `
        varying vec2 vAt;
        varying vec4 vColor;
        #include <fog_pars_fragment>
        void main() {
          float r = length(vAt);
          float hoof = 1.0 - smoothstep(0.82, 1.0, r);
          float heel = smoothstep(-0.3, -0.75, vAt.y) * (1.0 - smoothstep(0.2, 0.4, abs(vAt.x)));
          float wall = smoothstep(0.5, 0.68, r) * (1.0 - heel);
          float a = vColor.a * hoof * mix(0.5, 1.0, wall);
          if (a < 0.02) discard;
          gl_FragColor = vec4(vColor.rgb, a);
          #include <tonemapping_fragment>
          #include <colorspace_fragment>
          #include <fog_fragment>
        }`,
    });
    this.mesh = new THREE.Mesh(g, material);
    this.mesh.frustumCulled = false;
    this.mesh.renderOrder = 1; // on the road, under dust
    scene.add(this.mesh);
    this.next = 0;
    this.anchor = null; // { x, z } in the world
    this.dirty = false;
    this.last = -PRINT_LIFE; // when the newest was made
  }

  /// A print at (x, y, z) relative to the camera's origin `origin` (world x,
  /// z), of a horse going the way `way` ([x, y, z], length 1), in `kind`
  /// (IN_SNOW, IN_SAND, IN_MUD).
  add(origin, x, y, z, way, kind) {
    keepNear(this, origin);
    const k = this.next;
    this.next = (k + 1) % PRINT_SLOTS;
    this.at.array.set([x + origin.x - this.anchor.x, y + LIFT, z + origin.z - this.anchor.z, this.uniforms.now.value], k * 4);
    this.way.array.set([...way, kind], k * 4);
    this.dirty = true;
    this.last = this.uniforms.now.value;
  }

  /// Moves time on by `dt` s for a camera whose origin is at `origin`.
  update(origin, dt) {
    this.uniforms.now.value += dt;
    keepNear(this, origin);
    this.uniforms.shift.value.set(this.anchor.x - origin.x, 0, this.anchor.z - origin.z);
    if (this.dirty) this.at.needsUpdate = this.way.needsUpdate = true;
    this.dirty = false;
    this.mesh.visible = this.uniforms.now.value - this.last < PRINT_LIFE; // nothing to draw on other ground
  }

  /// No prints anywhere (another world).
  clear() {
    for (let k = 0; k < PRINT_SLOTS; k++) this.at.array[k * 4 + 3] = -1e6;
    this.dirty = true;
  }
}
