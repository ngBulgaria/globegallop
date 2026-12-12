// Life in the scenery (M24 B): the wind that sways plants, grass tufts and
// flowers right beside the road, and rivers that shimmer. All of it moves on
// the graphics chip (a few shader lines), from one clock: `wind`.
//
// Places for the wind and the water are chunk-local or road positions, never
// positions from the floating origin, which moves with the camera: the wind
// would blow faster the faster you ride.

import * as THREE from "../vendor/three/three.module.js";
import { hash } from "./track.js";

/// The shared clock and strength of the wind (render.js moves them on).
export const wind = { time: { value: 0 }, strength: { value: 1 } };
export const WIND_CALM = 1; // strength in fair weather...
export const WIND_RAIN = 2.2; // ...and in full rain

// Grass tufts beside the road: drawn up to TUFT_GONE m from the camera,
// growing out of the ground from there to TUFT_FULL m, so none pops up.
export const TUFT_FULL = 80;
export const TUFT_GONE = 115;
export const TUFT_NEAR = 0.8; // m beyond the road edge where they start...
export const TUFT_FAR = 7; // ...and how far out they go
const TUFT_SWAY = 0.09; // m a tuft's tip moves at wind strength 1
/// At most this many tufts in a 100 m chunk (the cap: turn it down here).
export const MAX_TUFTS = 320;

// Grass tufts and flowers beside the road, per region kind (as PALETTES):
// tufts per 5 m on each side, the share that flowers, flower colours (sRGB).
export const REGION_TUFTS = [
  { per: 6, flowers: 0.2, blooms: [[250, 214, 60], [246, 246, 236], [176, 120, 210]] }, // steppe
  { per: 1.2, flowers: 0, blooms: [] }, // desert: a few dry tufts
  { per: 1, flowers: 0, blooms: [] }, // snow: a few poking through
  { per: 5, flowers: 0.1, blooms: [[246, 246, 236]] }, // forest
  { per: 0, flowers: 0, blooms: [] }, // tech city: pavement
  { per: 0.6, flowers: 0, blooms: [] }, // old city: weeds between the stones
  { per: 7, flowers: 0.35, blooms: [[250, 214, 60], [246, 246, 236], [236, 120, 160], [150, 120, 220]] }, // village
];

/// How many tufts a segment's side gets: `per` (may have a fraction: the
/// rest by chance, from the hash bits `u` 0-1).
export function tuftCount(per, u) {
  return Math.floor(per) + (u < per - Math.floor(per) ? 1 : 0);
}

// The wind at chunk-local place p: a steady lean plus a sway, in gusts that
// roll across the land. Times the sway (m) of what it pushes.
const WIND = `
uniform float windTime;
uniform float windStrength;
vec2 windPush( vec2 p ) {
  float t = windTime * 1.6 + dot( p, vec2( 0.11, 0.07 ) );
  float gust = 0.55 + 0.45 * sin( windTime * 0.35 + dot( p, vec2( 0.013, 0.009 ) ) );
  return vec2( 0.8, 0.6 ) * windStrength * gust * ( 0.5 + 0.4 * sin( t ) + 0.2 * sin( t * 2.7 + 1.3 ) );
}`;

/// Makes the scenery material sway: each vertex by its `sway` attribute (m
/// at wind strength 1; 0 for what doesn't move, MeshBuilder `flex`).
export function swaying(material) {
  material.onBeforeCompile = (shader) => {
    shader.uniforms.windTime = wind.time;
    shader.uniforms.windStrength = wind.strength;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", `#include <common>\nattribute float sway;\n${WIND}`)
      .replace("#include <begin_vertex>", "#include <begin_vertex>\ntransformed.xz += windPush( position.xz ) * sway;");
  };
  return material;
}

/// The material for the tufts: lit like the ground under them (normals up,
/// on both faces), swaying, growing in with distance, flower heads in each
/// tuft's own colour (`bloom`; `head` marks the heads' vertices).
export function tuftMaterial() {
  const material = new THREE.MeshLambertMaterial({ vertexColors: true, side: THREE.DoubleSide });
  const f = (v) => v.toFixed(2);
  material.onBeforeCompile = (shader) => {
    shader.uniforms.windTime = wind.time;
    shader.uniforms.windStrength = wind.strength;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", `#include <common>
attribute float sway;
attribute float head;
attribute vec3 bloom;
${WIND}`)
      .replace("#include <begin_vertex>", `#include <begin_vertex>
float tuftDist = length( ( modelViewMatrix * instanceMatrix[ 3 ] ).xyz );
transformed *= 1.0 - smoothstep( ${f(TUFT_FULL)}, ${f(TUFT_GONE)}, tuftDist );
vec2 tuftPush = windPush( instanceMatrix[ 3 ].xz ) * sway * ${f(TUFT_SWAY)};
transformed += vec3( tuftPush.x, 0.0, tuftPush.y ) * mat3( instanceMatrix );`)
      .replace("#include <color_vertex>", "#include <color_vertex>\nvColor.rgb = mix( vColor.rgb, bloom, head );");
    // Both faces lit as the side facing up (three.js turns the normal round
    // for the back face).
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <normal_fragment_begin>", "#include <normal_fragment_begin>\nnormal = normalize( vNormal );");
  };
  return material;
}

/// One tuft, about 1 m tall (instances are scaled): five blades, dark at
/// the foot and light at the tip, and two flower (or seed) heads, each two
/// crossed diamonds. Normals point up.
export function tuftGeometry() {
  const pos = [];
  const col = [];
  const sway = [];
  const head = [];
  const vertex = (x, y, z, c, s, hd) => {
    pos.push(x, y, z);
    col.push(c, c, c);
    sway.push(s);
    head.push(hd);
  };
  const tips = [];
  for (let k = 0; k < 5; k++) {
    const h = hash(k * 977 + 11);
    const a = k * 1.3 + (h % 100) / 100;
    const ox = Math.cos(k * 2.4) * 0.12;
    const oz = Math.sin(k * 2.4) * 0.12;
    const tall = 0.6 + ((h >>> 8) % 40) / 100;
    const lean = 0.18 + ((h >>> 16) % 20) / 100;
    const ca = Math.cos(a);
    const sa = Math.sin(a);
    const tip = [ox + sa * lean, tall, oz + ca * lean];
    vertex(ox - ca * 0.06, 0, oz + sa * 0.06, 0.55, 0, 0);
    vertex(ox + ca * 0.06, 0, oz - sa * 0.06, 0.55, 0, 0);
    vertex(...tip, 1.1, 1, 0);
    tips.push(tip);
  }
  // Heads on the two tallest blades.
  for (const [x, y, z] of tips.sort((p, q) => q[1] - p[1]).slice(0, 2)) {
    const r = 0.07;
    for (const [dx, dz] of [[r, 0], [0, r]]) {
      const corners = [[x - dx, y, z - dz], [x, y + r, z], [x + dx, y, z + dz], [x, y - r, z]];
      for (const at of [corners[0], corners[1], corners[2], corners[0], corners[2], corners[3]]) vertex(...at, 1, 1, 1);
    }
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.setAttribute("normal", new THREE.Float32BufferAttribute(pos.map((_, i) => (i % 3 === 1 ? 1 : 0)), 3));
  g.setAttribute("color", new THREE.Float32BufferAttribute(col, 3));
  g.setAttribute("sway", new THREE.Float32BufferAttribute(sway, 1));
  g.setAttribute("head", new THREE.Float32BufferAttribute(head, 1));
  g.computeBoundingSphere();
  return g;
}

/// The tufts of one chunk as one instanced mesh, from `list` ([{ x, y, z
/// (chunk-local), yaw, size, color, bloom (linear [r, g, b]) }]); null for
/// none. Not culled by three.js: the chunk decides when it shows.
export function tuftMesh(geometry, material, list) {
  if (!list.length) return null;
  const n = Math.min(list.length, MAX_TUFTS);
  const mesh = new THREE.InstancedMesh(geometry, material, n);
  const bloom = new Float32Array(n * 3);
  const m = new THREE.Matrix4();
  const q = new THREE.Quaternion();
  const up = new THREE.Vector3(0, 1, 0);
  const at = new THREE.Vector3();
  const scale = new THREE.Vector3();
  const color = new THREE.Color();
  for (let k = 0; k < n; k++) {
    const t = list[k];
    m.compose(at.set(t.x, t.y, t.z), q.setFromAxisAngle(up, t.yaw), scale.set(t.size, t.size, t.size));
    mesh.setMatrixAt(k, m);
    mesh.setColorAt(k, color.setRGB(...t.color));
    bloom.set(t.bloom, k * 3);
  }
  // A copy of the tuft (a few dozen vertices) for the per-tuft flower
  // colours, so the chunk can throw it away with them.
  const g = geometry.clone();
  g.setAttribute("bloom", new THREE.InstancedBufferAttribute(bloom, 3));
  mesh.geometry = g;
  mesh.frustumCulled = false;
  mesh.matrixAutoUpdate = false;
  return mesh;
}

// Water (rivers under broken bridges): glints that drift over it. The road
// position comes in as `waterAt` ([s from a multiple of 600 m, x]); the
// waves' frequencies along s are whole numbers of turns per 600 m, so the
// pattern is the same whatever multiple a chunk counts from.
export const WATER_PERIOD = 600;
const TURN = (2 * Math.PI) / WATER_PERIOD;

export function waterMaterial() {
  const material = new THREE.MeshLambertMaterial({
    vertexColors: true, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2,
  });
  const k = (turns) => (turns * TURN).toFixed(5);
  material.onBeforeCompile = (shader) => {
    shader.uniforms.windTime = wind.time;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nattribute vec2 waterAt;\nvarying vec2 vWater;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvWater = waterAt;");
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nuniform float windTime;\nvarying vec2 vWater;")
      .replace("#include <color_fragment>", `#include <color_fragment>
float waves = sin( vWater.x * ${k(86)} + vWater.y * 0.35 + windTime * 1.7 ) * sin( vWater.x * ${k(38)} - vWater.y * 0.8 - windTime * 1.2 );
diffuseColor.rgb += smoothstep( 0.45, 0.9, waves ) * vec3( 0.16, 0.26, 0.32 );
diffuseColor.rgb *= 0.92 + 0.08 * sin( vWater.x * ${k(12)} + vWater.y * 0.05 - windTime * 0.6 );`);
  };
  return material;
}
