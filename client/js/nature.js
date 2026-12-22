// Life in the scenery (M24 B): the wind that sways plants, lamps and neon
// that shine (M39 C), grass tufts and flowers right beside the road, rivers
// that mirror the sky, and the road when it is wet. All of it moves on
// the graphics chip (a few shader lines), from one clock: `wind`.
//
// Places for the wind and the water are chunk-local or road positions, never
// positions from the floating origin, which moves with the camera: the wind
// would blow faster the faster you ride.

import * as THREE from "../vendor/three/three.module.js";
import { hash } from "./track.js";
import { cloudShadows, mirrorsSky } from "./sky.js";
import { weather } from "./weather.js";

/// The shared clock and strength of the wind (render.js moves them on).
export const wind = { time: { value: 0 }, strength: { value: 1 } };
export const WIND_WAY = [0.8, 0.6]; // the way it blows (x, z in the world; length 1)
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
  return vec2( ${WIND_WAY} ) * windStrength * gust * ( 0.5 + 0.4 * sin( t ) + 0.2 * sin( t * 2.7 + 1.3 ) );
}`;

/// Makes the scenery material sway and shine: each vertex by its `sway`
/// attribute (m at wind strength 1; 0 for what doesn't move, MeshBuilder
/// `flex`). Below 0 it stands still and shines by itself (M39 C), that many
/// times its colour in fair weather and more in rain (weather.js): lamps,
/// neon, lit windows (MeshBuilder `shine`).
export function swaying(material) {
  material.onBeforeCompile = (shader) => {
    shader.uniforms.windTime = wind.time;
    shader.uniforms.windStrength = wind.strength;
    shader.uniforms.lights = weather.lights;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", `#include <common>\nattribute float sway;\nvarying float vShine;\n${WIND}`)
      .replace("#include <begin_vertex>", `#include <begin_vertex>
transformed.xz += windPush( position.xz ) * max( sway, 0.0 );
vShine = max( - sway, 0.0 );`);
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nvarying float vShine;\nuniform float lights;")
      .replace("#include <emissivemap_fragment>",
        "#include <emissivemap_fragment>\ntotalEmissiveRadiance += diffuseColor.rgb * vShine * lights;");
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

// Water (rivers under broken bridges): the sky mirrored in it, the more the
// lower you look at it, broken by ripples, with the sun glittering (M39 C);
// on Low only glints that drift over it. The road position comes in as
// `waterAt` ([s from a multiple of 600 m, x]); the
// waves' frequencies along s are whole numbers of turns per 600 m, so the
// pattern is the same whatever multiple a chunk counts from.
export const WATER_PERIOD = 600;
const TURN = (2 * Math.PI) / WATER_PERIOD;
const RIPPLES_TO = 35; // m: ripples as steep as they are up to here
const GLITTER = [250, 14]; // how small each glint of the sun is, and how bright (sky.js skyMirror)

export function waterMaterial() {
  const material = new THREE.MeshLambertMaterial({
    vertexColors: true, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2,
  });
  const k = (turns) => (turns * TURN).toFixed(5);
  material.onBeforeCompile = (shader) => {
    mirrorsSky(shader);
    shader.uniforms.windTime = wind.time;
    shader.uniforms.roadWet = weather.wet;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nattribute vec2 waterAt;\nvarying vec2 vWater;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvWater = waterAt;");
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nuniform float windTime;\nuniform float roadWet;\nvarying vec2 vWater;")
      .replace("#include <color_fragment>", `#include <color_fragment>
#ifndef USE_MIRROR
float waves = sin( vWater.x * ${k(86)} + vWater.y * 0.35 + windTime * 1.7 ) * sin( vWater.x * ${k(38)} - vWater.y * 0.8 - windTime * 1.2 );
diffuseColor.rgb += smoothstep( 0.45, 0.9, waves ) * vec3( 0.16, 0.26, 0.32 );
#endif
diffuseColor.rgb *= 0.92 + 0.08 * sin( vWater.x * ${k(12)} + vWater.y * 0.05 - windTime * 0.6 );`)
      // The ripples' slopes: four waves across one another, livelier in the
      // rain, flatter far off, where they are too small to see.
      .replace("#include <opaque_fragment>", `#ifdef USE_MIRROR
float waterFar = length( vFogRel );
vec3 waterWay = vFogRel / waterFar;
vec2 ripple = vec2( 0.03, 0.05 ) * cos( vWater.x * ${k(86)} + vWater.y * 0.35 + windTime * 1.7 )
	+ vec2( -0.05, 0.03 ) * cos( vWater.x * ${k(38)} - vWater.y * 0.8 - windTime * 1.2 )
	+ vec2( 0.04, 0.04 ) * cos( vWater.x * ${k(240)} + vWater.y * 1.6 + windTime * 2.6 )
	+ vec2( -0.03, 0.05 ) * cos( vWater.x * ${k(410)} - vWater.y * 2.9 - windTime * 3.4 );
ripple *= ( 1.0 + roadWet ) * min( 1.0, ${RIPPLES_TO.toFixed(1)} / waterFar );
vec3 waterUp = normalize( vec3( ripple.x, 1.0, ripple.y ) );
float waterFacing = max( dot( - waterWay, waterUp ), 0.0 );
outgoingLight = mix( outgoingLight, skyMirror( reflect( waterWay, waterUp ), ${GLITTER[0].toFixed(1)}, ${GLITTER[1].toFixed(1)} ),
	0.04 + 0.96 * pow( 1.0 - waterFacing, 5.0 ) );
#endif
#include <opaque_fragment>`);
  };
  return material;
}

// The wet road (M39 C): how much darker it gets, dry spots and puddles; how
// much of the sky they mirror at most (from low down; hardly any from above);
// how small the sun's glint is and how bright (it must not hide the road).
// Puddles lie where the clouds' noise, laid over PUDDLE_TILE m (across, along;
// a whole part of 600 m, chunks.js TEX_PERIOD), is over PUDDLE_FROM to
// PUDDLE_TO. ROAD_TILE: the road's texture covers this much of it.
const WET_DARK = 0.22;
const PUDDLE_DARK = 0.4;
const WET_SHINE = 0.45;
const PUDDLE_SHINE = 0.9;
const WET_GLINT = [60, 4];
const PUDDLE_TILE = [24, 30];
const PUDDLE_FROM = 0.59;
const PUDDLE_TO = 0.63;
const ROAD_TILE = [14, 20];

/// Lets the road's material get wet (weather.js `wet`): darker, mirroring
/// the sky at a low angle, with puddles (graphics levels that mirror).
export function wetted(material) {
  const before = material.onBeforeCompile;
  const f = (v) => v.toFixed(3);
  material.onBeforeCompile = (shader, renderer) => {
    before.call(material, shader, renderer);
    mirrorsSky(shader);
    shader.uniforms.roadWet = weather.wet;
    shader.uniforms.puddleMap = cloudShadows.map;
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nuniform float roadWet;\nuniform sampler2D puddleMap;")
      .replace("#include <color_fragment>", `#include <color_fragment>
	float puddle = 0.0;
	#ifdef USE_MIRROR
		if ( roadWet > 0.0 ) puddle = smoothstep( ${f(PUDDLE_FROM)}, ${f(PUDDLE_TO)}, texture2D( puddleMap,
			vMapUv * vec2( ${f(ROAD_TILE[0] / PUDDLE_TILE[0])}, ${(ROAD_TILE[1] / PUDDLE_TILE[1]).toFixed(7)} ) ).r );
	#endif
	diffuseColor.rgb *= 1.0 - roadWet * mix( ${f(WET_DARK)}, ${f(PUDDLE_DARK)}, puddle );`)
      .replace("#include <opaque_fragment>", `#ifdef USE_MIRROR
	if ( roadWet > 0.0 ) {
		vec3 roadWay = normalize( vFogRel );
		float roadFacing = saturate( dot( normal, normalize( vViewPosition ) ) );
		float shine = roadWet * mix( ${f(WET_SHINE)}, ${f(PUDDLE_SHINE)}, puddle ) * ( 0.05 + 0.95 * pow( 1.0 - roadFacing, 5.0 ) );
		outgoingLight = mix( outgoingLight, skyMirror( vec3( roadWay.x, abs( roadWay.y ), roadWay.z ),
			${f(WET_GLINT[0])}, ${f(WET_GLINT[1])} ), shine );
	}
#endif
#include <opaque_fragment>`);
  };
  return material;
}
