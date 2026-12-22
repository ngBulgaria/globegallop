// Things that move in the land by themselves (M39 E): windmill sails, flags,
// smoke from chimneys, and birds. scenery.js notes where they are while a
// chunk is built (MeshBuilder.note); here they become a few meshes per
// chunk. The graphics chip moves them all, from the wind's clock (nature.js
// `wind`). Sails and flags are drawn on every graphics level, smoke and birds
// by the level's `life` (graphics.js).

import * as THREE from "../vendor/three/three.module.js";
import { hash } from "./track.js";
import { MeshBuilder, SAIL_CLOTH, SAIL_SPAR } from "./scenery.js";
import { WIND_WAY, wind } from "./nature.js";
import { weather } from "./weather.js";

export const SMOKE_GONE = 420; // m: chunks farther off show no smoke...
export const FLAGS_GONE = 450; // ...and no flags (a few pixels)
const PUFFS = 12; // of smoke over each chimney
const SMOKE_TIME = 7; // s a puff rises...
const SMOKE_UP = 7; // ...m, drifting off with the wind
const SMOKE_DRIFT = 5;
const SAIL_TURN = 0.55; // rad/s

/// Pixels per metre 1 m away (render.js keeps it up to date), for smoke.
export const smokeScale = { value: 500 };

// Four sails, 1 m long, turning about the x axis: a spar with cloth on one
// side of it. Painted by the instance: the cloth in its colour, the spar dark.
function sailShape() {
  const b = new MeshBuilder();
  for (let k = 0; k < 4; k++) {
    const pitch = (k * Math.PI) / 2;
    const along = (up, aside) => ({ x: 0, y: Math.cos(pitch) * up - Math.sin(pitch) * aside,
      z: Math.sin(pitch) * up + Math.cos(pitch) * aside, pitch });
    b.add(SAIL_SPAR, { ...along(0.5, 0), sx: 0.035, sy: 1, sz: 0.03 }, [0.3, 0.2, 0.13]);
    b.add(SAIL_CLOTH, { ...along(0.58, 0.085), sx: 0.012, sy: 0.76, sz: 0.14 }, [0.8, 0.8, 0.8], [1, 1, 1]);
  }
  return b.geometry();
}

// A flag 1 m long and 0.62 m high, flying toward +x from its pole.
function flagShape() {
  const g = new THREE.PlaneGeometry(1, 0.62, 8, 2).translate(0.5, 0, 0);
  g.deleteAttribute("uv");
  return g;
}

/// The materials: { sails, flags, smoke, birds }. Sails and flags are lit
/// (render.js lets the clouds' shadows fall on them).
export function lifeMaterials() {
  const sails = new THREE.MeshLambertMaterial({ vertexColors: true, side: THREE.DoubleSide });
  sails.onBeforeCompile = (shader) => {
    shader.uniforms.windTime = wind.time;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", `#include <common>
uniform float windTime;
vec3 turned( vec3 v ) {
	float a = windTime * ${SAIL_TURN.toFixed(2)} + instanceMatrix[ 3 ].x * 1.7 + instanceMatrix[ 3 ].z;
	return vec3( v.x, v.y * cos( a ) - v.z * sin( a ), v.y * sin( a ) + v.z * cos( a ) );
}`)
      .replace("#include <beginnormal_vertex>", "#include <beginnormal_vertex>\nobjectNormal = turned( objectNormal );")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\ntransformed = turned( transformed );");
  };
  sails.customProgramCacheKey = () => "sails";
  const flags = new THREE.MeshLambertMaterial({ side: THREE.DoubleSide });
  flags.onBeforeCompile = (shader) => {
    shader.uniforms.windTime = wind.time;
    shader.uniforms.windStrength = wind.strength;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nuniform float windTime;\nuniform float windStrength;")
      // Waves run out along it, higher toward the free end; it hangs a
      // little in a light wind.
      .replace("#include <beginnormal_vertex>", `#include <beginnormal_vertex>
float flagWave = position.x * 9.0 - windTime * 8.0 + instanceMatrix[ 3 ].x + instanceMatrix[ 3 ].z;
objectNormal = normalize( vec3( - cos( flagWave ) * position.x * 0.9, 0.0, 1.0 ) );`)
      .replace("#include <begin_vertex>", `#include <begin_vertex>
transformed.z += sin( flagWave ) * position.x * 0.1;
transformed.y -= position.x * position.x * 0.3 / ( 0.5 + windStrength );`);
  };
  flags.customProgramCacheKey = () => "flags";
  return { sails, flags, smoke: smokeMaterial(), birds: birdMaterial() };
}

/// Smoke: each puff rises from its chimney, drifts off with the wind, grows
/// and thins out, then starts again (`puff`: when in the round, how big, m).
function smokeMaterial() {
  const f = (v) => v.toFixed(2);
  return new THREE.ShaderMaterial({
    uniforms: { ...THREE.UniformsUtils.clone(THREE.UniformsLib.fog), windTime: wind.time, windStrength: wind.strength,
      perMetre: smokeScale },
    fog: true, transparent: true, depthWrite: false,
    vertexShader: `
      attribute vec2 puff;
      uniform float windTime;
      uniform float windStrength;
      uniform float perMetre;
      varying float vCover;
      #include <fog_pars_vertex>
      void main() {
        float t = fract(windTime / ${f(SMOKE_TIME)} + puff.x);
        vec3 p = position;
        p.y += ${f(SMOKE_UP)} * t * (1.0 - 0.3 * t);
        p.xz += vec2(${WIND_WAY.map(f)}) * windStrength * ${f(SMOKE_DRIFT)} * t * t + 0.25 * sin(puff.x * 40.0 + t * 5.0) * t;
        vec4 mvPosition = modelViewMatrix * vec4(p, 1.0);
        gl_Position = projectionMatrix * mvPosition;
        gl_PointSize = puff.y * (0.5 + 2.6 * t) * perMetre / max(-mvPosition.z, 1.0);
        vCover = 0.5 * smoothstep(0.0, 0.12, t) * (1.0 - t);
        #include <fog_vertex>
      }`,
    fragmentShader: `
      varying float vCover;
      #include <fog_pars_fragment>
      void main() {
        float a = vCover * (1.0 - smoothstep(0.1, 1.0, length(gl_PointCoord - 0.5) * 2.0));
        if (a < 0.01) discard;
        gl_FragColor = vec4(0.33, 0.33, 0.35, a);
        #include <tonemapping_fragment>
        #include <colorspace_fragment>
        #include <fog_fragment>
      }`,
  });
}

/// The shapes every chunk's sails and flags share.
export function lifeShapes() {
  return { sails: sailShape(), flags: flagShape() };
}

/// The meshes for what a chunk noted (`notes`: [{ kind: "sails" | "flags" |
/// "smoke", x, y, z (chunk-local), yaw, size, color (linear) }]), by kind.
export function lifeMeshes(shapes, materials, notes) {
  const out = {};
  const m = new THREE.Matrix4();
  const q = new THREE.Quaternion();
  const up = new THREE.Vector3(0, 1, 0);
  for (const kind of ["sails", "flags"]) {
    const list = notes.filter((n) => n.kind === kind);
    if (!list.length) continue;
    const mesh = new THREE.InstancedMesh(shapes[kind], materials[kind], list.length);
    list.forEach((n, k) => {
      m.compose(new THREE.Vector3(n.x, n.y, n.z), q.setFromAxisAngle(up, n.yaw), new THREE.Vector3(n.size, n.size, n.size));
      mesh.setMatrixAt(k, m);
      mesh.setColorAt(k, new THREE.Color(...n.color));
    });
    out[kind] = mesh;
  }
  const chimneys = notes.filter((n) => n.kind === "smoke");
  if (chimneys.length) {
    const g = new THREE.BufferGeometry();
    const each = chimneys.flatMap((n) => Array.from({ length: PUFFS }, (_, k) => [n, k]));
    g.setAttribute("position", new THREE.Float32BufferAttribute(each.flatMap(([n]) => [n.x, n.y, n.z]), 3));
    g.setAttribute("puff", new THREE.Float32BufferAttribute(each.flatMap(([n, k]) =>
      [k / PUFFS + (hash(Math.round(n.x * 7 + n.z * 13)) % 100) / 100, n.size]), 2));
    out.smoke = new THREE.Points(g, materials.smoke);
    out.smoke.renderOrder = 2;
  }
  for (const mesh of Object.values(out)) {
    mesh.frustumCulled = false; // the chunk decides when it shows
    mesh.matrixAutoUpdate = false;
  }
  return out;
}

/// Throws away what `lifeMeshes` made (not the shapes they share).
export function dropLife(life) {
  for (const [kind, mesh] of Object.entries(life)) {
    if (kind === "smoke") mesh.geometry.dispose();
    else mesh.dispose();
  }
}

// ---- Birds ---------------------------------------------------------------------

const FLOCKS = 2; // in sight at most
const FLOCK_EVERY = 700; // m of road for each flock
const BIRDS = 7; // in a flock
const FLOCK_BEHIND = 60; // m behind the camera a flock is let go
/// How big birds are (m, half their wingspan) by region kind (as PALETTES), 0
/// for none: vultures over the desert, crows over the snow, no birds in the
/// tech city.
const BIRD_SIZE = [0.55, 1.1, 0.6, 0.5, 0, 0.45, 0.5];

/// A bird: `position` x across its wings (-1 to 1), z along its body, `seed`
/// its own numbers (0-1). They circle, flapping and gliding by turns.
function birdMaterial() {
  return new THREE.ShaderMaterial({
    uniforms: { ...THREE.UniformsUtils.clone(THREE.UniformsLib.fog), windTime: wind.time, clear: weather.clear,
      size: { value: 0.5 } },
    fog: true, side: THREE.DoubleSide,
    vertexShader: `
      attribute vec4 seed;
      uniform float windTime;
      uniform float clear;
      uniform float size;
      #include <fog_pars_vertex>
      void main() {
        float reach = 14.0 + 26.0 * seed.x;
        float pace = (6.0 + 2.0 * seed.y) * (0.7 + 0.6 * size) / reach;
        float a = windTime * pace + seed.z * 6.283;
        vec2 out2 = vec2(cos(a), sin(a));
        vec2 ahead = vec2(-out2.y, out2.x);
        float glide = smoothstep(-0.2, 0.5, sin(windTime * (0.3 + 0.2 * seed.w) + seed.w * 30.0));
        float flap = sin(windTime * (13.0 - 7.0 * min(size, 1.2)) + seed.w * 50.0) * (1.0 - glide) + 0.25 * glide;
        float wing = abs(position.x);
        // Banked into the turn; in the rain they are gone.
        vec3 local = vec3(position.x, wing * flap * 0.55 + position.x * 0.3, position.z) * size * smoothstep(0.3, 0.7, clear);
        vec3 p = vec3(out2.x * reach, 6.0 * seed.y + 1.5 * sin(a * 2.0 + seed.w * 9.0), out2.y * reach);
        p += vec3(out2.x, 0.0, out2.y) * local.x + vec3(0.0, local.y, 0.0) + vec3(ahead.x, 0.0, ahead.y) * local.z;
        vec4 mvPosition = modelViewMatrix * vec4(p, 1.0);
        gl_Position = projectionMatrix * mvPosition;
        #include <fog_vertex>
      }`,
    fragmentShader: `
      #include <fog_pars_fragment>
      void main() {
        gl_FragColor = vec4(0.035, 0.035, 0.045, 1.0);
        #include <tonemapping_fragment>
        #include <colorspace_fragment>
        #include <fog_fragment>
      }`,
  });
}

/// Where flock `i` circles: at road position s, x across, up above the road.
export function flockAt(i) {
  const h = hash(i * 7919 + 77);
  const side = h % 2 ? 1 : -1;
  return { s: (i + 0.2 + ((h >>> 4) % 100) / 160) * FLOCK_EVERY, x: side * (25 + ((h >>> 11) % 60)), up: 24 + ((h >>> 18) % 22) };
}

export class Birds {
  constructor(scene, material) {
    // Two bent wings and a body with a tail.
    const wing = (x) => [0, 0, -0.22, x * 0.5, 0, -0.3, 0, 0, 0.18, x * 0.5, 0, -0.3, x * 0.5, 0, 0.08, 0, 0, 0.18,
      x * 0.5, 0, -0.3, x, 0, 0.12, x * 0.5, 0, 0.08];
    const body = [0, 0, -0.5, 0.09, 0, 0, -0.09, 0, 0, 0.09, 0, 0, 0.12, 0, 0.5, -0.09, 0, 0, 0.12, 0, 0.5, -0.12, 0, 0.5, -0.09, 0, 0];
    const position = new THREE.Float32BufferAttribute([...wing(-1), ...wing(1), ...body].map((v, k) => (k % 3 === 2 ? -v : v)), 3);
    this.flocks = Array.from({ length: FLOCKS }, (_, f) => {
      const g = new THREE.InstancedBufferGeometry();
      g.setAttribute("position", position);
      const seed = Float32Array.from({ length: BIRDS * 4 }, (_, k) => (hash(k * 31 + f * 997 + 5) % 1000) / 1000);
      g.setAttribute("seed", new THREE.InstancedBufferAttribute(seed, 4));
      g.instanceCount = BIRDS;
      const mine = material.clone(); // its own size; the clocks stay shared
      Object.assign(mine.uniforms, { windTime: material.uniforms.windTime, clear: material.uniforms.clear });
      const mesh = new THREE.Mesh(g, mine);
      mesh.frustumCulled = false;
      mesh.visible = false;
      scene.add(mesh);
      return mesh;
    });
  }

  /// The flocks ahead of road position `camU`. `place(s, x, up)`: where
  /// that is from the camera's origin; `kindAt(s)`: the region there.
  update(camU, shown, place, kindAt) {
    let i = Math.floor((camU - FLOCK_BEHIND) / FLOCK_EVERY) - 1;
    this.flocks.forEach((mesh) => {
      while (flockAt(i).s < camU - FLOCK_BEHIND) i++;
      const at = flockAt(i++);
      const size = shown ? BIRD_SIZE[kindAt(at.s)] ?? 0 : 0;
      mesh.visible = size > 0;
      if (!size) return;
      mesh.material.uniforms.size.value = size;
      const p = place(at.s, at.x, at.up);
      mesh.position.set(p.x, p.y, p.z);
    });
  }
}
