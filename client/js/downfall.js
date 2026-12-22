// Rain, snow and drifting leaves as 3D particles (M39 D). They hang in a box
// round the camera and stay where they are in the world as you ride through
// them, so they come at you as fast as you go; what leaves the box on one
// side comes back in on the other. All of that is a few lines in the shader:
// nothing is done for a single flake on the processor.

import * as THREE from "../vendor/three/three.module.js";
import { ease } from "./camera.js";

// What falls: how many at most (graphics.js `fall` says how much of it), the
// box it falls in (m), how it moves (m/s: down, and with the wind) and swings
// (m), how big it is (radius, m; for leaves half the length) and never
// thinner than (pixels), for how long the picture is taken (s: the streak it
// leaves), its colour (linear) and how solid it is.
export const FALLS = {
  rain: { most: 1500, box: [26, 14, 26], down: 9, wind: 1.2, swing: 0, size: 0.006, least: 0.6, shutter: 1 / 45,
    color: [0.72, 0.8, 0.9], solid: 0.5 },
  snow: { most: 1100, box: [30, 14, 30], down: 1.3, wind: 0.8, swing: 0.35, size: 0.026, least: 1.1, shutter: 1 / 350,
    color: [0.95, 0.97, 1], solid: 0.95 },
  leaves: { most: 140, box: [28, 10, 28], down: 0.9, wind: 1.1, swing: 0.6, size: 0.085, solid: 0.95 },
};
const WIND_WAY = [0.8, 0.6]; // the way the wind blows (nature.js WIND)
const AHEAD = 0.32; // the box's middle lies this share of it ahead of the camera: less falls behind it unseen
const SPEED_RATE = 8; // 1/s: how fast the streaks follow the camera's speed
const JUMP = 4; // m the camera moves in a frame at most; more is a cut or a jump, no speed
const LEAVES = [[0.58, 0.19, 0.03], [0.69, 0.36, 0.04], [0.25, 0.32, 0.03], [0.46, 0.09, 0.02]]; // colours (linear)

/// `v` within 0 to `size`, however far off (positions in the world are
/// doubles here; the shader gets the small rest).
export function wrapped(v, size) {
  return ((v % size) + size) % size;
}

// Where a flake is: the same for all that falls. Close to the box's sides
// they fade, and right before the camera.
const PLACE = `
  attribute vec4 seed;
  uniform vec3 box;
  uniform vec3 moved;
  uniform vec3 middle;
  uniform float swing;
  uniform float clock;
  vec3 placeOf() {
    vec3 p = mod(seed.xyz * box + moved, box) - 0.5 * box + middle;
    float turn = clock * (1.0 + seed.w) + seed.w * 40.0;
    return p + swing * vec3(sin(turn), 0.0, cos(turn * 0.8));
  }
  float fadeOf(vec3 p, float depth) {
    vec3 side = abs(p - middle) / (0.5 * box);
    return (1.0 - smoothstep(0.7, 1.0, max(side.x, side.z))) * smoothstep(0.7, 2.0, depth);
  }`;
const HIDDEN = "gl_Position = vec4(2.0, 2.0, 2.0, 1.0);";

// Rain and snow: a streak from where it is to where it was when the picture
// began, as the camera saw it, with round ends (a flake standing still is a dot).
const STREAK_VERTEX = `${PLACE}
  uniform vec3 streak;
  uniform float size;
  uniform float least;
  uniform vec2 screen;
  uniform float perMetre;
  varying vec2 vAt;
  varying float vLong;
  varying float vShow;
  void main() {
    vec3 p = placeOf();
    vec4 head = viewMatrix * vec4(p, 1.0);
    vec4 tail = viewMatrix * vec4(p - streak, 1.0);
    if (max(head.z, tail.z) > -0.5) { ${HIDDEN} return; }
    float real = size * perMetre / -head.z;
    float r = max(real, least);
    vec4 a = projectionMatrix * head;
    vec4 b = projectionMatrix * tail;
    vec2 from = a.xy / a.w * 0.5 * screen;
    vec2 to = b.xy / b.w * 0.5 * screen;
    float far = length(to - from);
    vec2 along = far > 0.01 ? (to - from) / far : vec2(0.0, 1.0);
    vec2 at = mix(from - along * r, to + along * r, position.y) + vec2(-along.y, along.x) * r * position.x;
    gl_Position = vec4(at / (0.5 * screen), mix(a.z / a.w, b.z / b.w, position.y), 1.0);
    vLong = far / r;
    vAt = vec2(position.x, position.y * (vLong + 2.0) - 1.0);
    vShow = fadeOf(p, -head.z) * min(1.0, 0.35 + 0.65 * real / least);
  }`;
const STREAK_FRAGMENT = `
  uniform vec3 color;
  uniform float solid;
  varying vec2 vAt;
  varying float vLong;
  varying float vShow;
  void main() {
    float off = length(vec2(vAt.x, vAt.y - clamp(vAt.y, 0.0, vLong)));
    float a = solid * vShow * (1.0 - smoothstep(0.35, 1.0, off));
    if (a < 0.01) discard;
    gl_FragColor = vec4(color, a);
    #include <tonemapping_fragment>
    #include <colorspace_fragment>
  }`;

// Leaves: flat, tumbling about two axes, lit more when they lie flat.
const LEAF_VERTEX = `${PLACE}
  uniform float size;
  varying vec2 vAt;
  varying vec4 vTint;
  void main() {
    vec3 p = placeOf();
    float turn = clock * (1.6 + 2.0 * seed.w) + seed.w * 50.0;
    float tip = clock * (1.1 + 1.3 * fract(seed.w * 7.0)) + seed.w * 90.0;
    vec3 across = vec3(cos(turn), 0.0, sin(turn));
    vec3 along = vec3(-sin(turn) * sin(tip), cos(tip), cos(turn) * sin(tip));
    vAt = vec2(position.x, position.y * 2.0 - 1.0);
    vec4 at = viewMatrix * vec4(p + size * (across * vAt.x * 0.6 + along * vAt.y), 1.0);
    if (at.z > -0.5) { ${HIDDEN} return; }
    gl_Position = projectionMatrix * at;
    float pick = floor(fract(seed.w * 13.0) * 4.0);
    vec3 tint = pick < 1.0 ? vec3(${LEAVES[0]}) : pick < 2.0 ? vec3(${LEAVES[1]}) : pick < 3.0 ? vec3(${LEAVES[2]}) : vec3(${LEAVES[3]});
    vTint = vec4(tint * (0.65 + 0.5 * abs(cross(across, along).y)), fadeOf(p, -at.z));
  }`;
const LEAF_FRAGMENT = `
  uniform float solid;
  varying vec2 vAt;
  varying vec4 vTint;
  void main() {
    if (abs(vAt.x) > 1.0 - vAt.y * vAt.y) discard; // pointed at both ends
    gl_FragColor = vec4(vTint.rgb * (abs(vAt.x) < 0.08 ? 0.8 : 1.0), vTint.a * solid);
    #include <tonemapping_fragment>
    #include <colorspace_fragment>
  }`;

export class Downfall {
  constructor(scene) {
    this.clock = { value: 0 };
    this.screen = { value: new THREE.Vector2(1, 1) };
    this.perMetre = { value: 500 };
    this.kinds = Object.entries(FALLS).map(([name, fall]) => this.make(scene, name, fall));
    this.last = null; // where the camera was in the world
    this.speed = new THREE.Vector3(); // m/s, the camera's
    this.way = new THREE.Vector3();
  }

  /// One kind of what falls: a quad per flake, each with its own place (`seed`).
  make(scene, name, fall) {
    const g = new THREE.InstancedBufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute([-1, 0, 0, 1, 0, 0, 1, 1, 0, -1, 1, 0], 3));
    g.setIndex([0, 1, 2, 0, 2, 3]);
    const seed = new Float32Array(fall.most * 4).map(() => Math.random());
    g.setAttribute("seed", new THREE.InstancedBufferAttribute(seed, 4));
    const leaf = name === "leaves";
    const material = new THREE.ShaderMaterial({
      uniforms: {
        box: { value: new THREE.Vector3(...fall.box) }, moved: { value: new THREE.Vector3() },
        middle: { value: new THREE.Vector3() }, streak: { value: new THREE.Vector3() },
        swing: { value: fall.swing }, size: { value: fall.size }, least: { value: 1 }, solid: { value: 0 },
        color: { value: new THREE.Color(...(fall.color ?? [1, 1, 1])) },
        clock: this.clock, screen: this.screen, perMetre: this.perMetre,
      },
      vertexShader: leaf ? LEAF_VERTEX : STREAK_VERTEX,
      fragmentShader: leaf ? LEAF_FRAGMENT : STREAK_FRAGMENT,
      transparent: true, depthWrite: false, side: THREE.DoubleSide,
    });
    const mesh = new THREE.Mesh(g, material);
    mesh.frustumCulled = false;
    mesh.renderOrder = 4; // over dust and glows
    mesh.visible = false;
    scene.add(mesh);
    return { name, fall, mesh, fallen: new THREE.Vector3() };
  }

  /// Moves everything on by `dt` s. amounts: { rain, snow, leaves } (0-1);
  /// `camera` in a world whose origin is at `origin` (x, z); `share` (0-1):
  /// how much of it the graphics level draws; `wind`: its strength; `pixels`
  /// ([w, h]) of the picture and how many a metre has 1 m away.
  update(amounts, camera, origin, dt, share, wind, pixels, perMetre) {
    this.follow(camera, origin, dt);
    this.clock.value = (this.clock.value + dt) % 3600;
    this.screen.value.set(...pixels);
    this.perMetre.value = perMetre;
    camera.getWorldDirection(this.way);
    for (const { name, fall, mesh, fallen } of this.kinds) {
      const amount = amounts[name];
      mesh.visible = amount >= 0.02;
      if (!mesh.visible) continue;
      mesh.geometry.instanceCount = Math.ceil(fall.most * share * amount);
      const u = mesh.material.uniforms;
      const way = [fall.wind * wind * WIND_WAY[0], -fall.down, fall.wind * wind * WIND_WAY[1]];
      const at = [origin.x, 0, origin.z];
      const step = (v, k, axis) => {
        const size = fall.box[k];
        const middle = camera.position[axis] + this.way[axis] * AHEAD * size;
        fallen[axis] = wrapped(fallen[axis] + v * dt, size);
        u.middle.value[axis] = middle;
        u.moved.value[axis] = wrapped(fallen[axis] - middle - at[k], size);
        u.streak.value[axis] = (v - this.speed[axis]) * (fall.shutter ?? 0);
      };
      way.forEach((v, k) => step(v, k, "xyz"[k]));
      u.least.value = (fall.least ?? 1) * Math.max(1, pixels[1] / 900);
      u.solid.value = fall.solid * Math.min(1, amount * 1.5);
    }
  }

  /// The camera's speed through the world, for the streaks: smooth, and
  /// none from a cut or a jump.
  follow(camera, origin, dt) {
    const now = { x: camera.position.x + origin.x, y: camera.position.y, z: camera.position.z + origin.z };
    const { last } = this;
    this.last = now;
    if (!last || dt <= 0) return;
    const d = { x: now.x - last.x, y: now.y - last.y, z: now.z - last.z };
    if (Math.hypot(d.x, d.y, d.z) > JUMP) return;
    for (const axis of ["x", "y", "z"]) this.speed[axis] = ease(this.speed[axis], d[axis] / dt, SPEED_RATE, dt);
  }
}
