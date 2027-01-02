// The materials and textures of the world, made once (render.js): the ground's and
// the road's patterns, water, plants, billboards, and the soft blobs of shadow.

import * as THREE from "../vendor/three/three.module.js";
import { lifeMaterials } from "./life.js";
import { swaying, tuftMaterial, waterMaterial, wetted } from "./nature.js";

/// How dark the soft blobs under scenery are, in fair weather.
export const SCENERY_BLOB_DARK = 0.3;

/// Everything the world is drawn with.
export function makeMaterials(gl, billboardTexture) {
  const aniso = Math.min(8, gl.capabilities.getMaxAnisotropy());
  return {
    // The ground's patterns, one a colour channel, picked by region (M26 D:
    // surfaced; track.js SURFACES).
    terrain: surfaced(new THREE.MeshLambertMaterial({ vertexColors: true, map: groundTexture(aniso) })),
    road: wetted(surfaced(new THREE.MeshLambertMaterial({ vertexColors: true, map: roadTexture(aniso) }))),
    decal: new THREE.MeshLambertMaterial({
      vertexColors: true, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2,
    }),
    // River water: it mirrors the sky (nature.js).
    water: waterMaterial(),
    // Plants sway in the wind, lamps shine (nature.js); buildings and posts stand still.
    scenery: swaying(new THREE.MeshLambertMaterial({ vertexColors: true, side: THREE.DoubleSide })),
    tufts: tuftMaterial(),
    life: lifeMaterials(),
    // Billboard faces: lit boards, so not shaded nor tone mapped: the art
    // shows as drawn (fog still applies).
    billboard: new THREE.MeshBasicMaterial({ map: billboardTexture, toneMapped: false }),
    shadow: new THREE.MeshBasicMaterial({
      color: 0x000000, map: spotTexture(0.5, 0.7), transparent: true, opacity: SCENERY_BLOB_DARK, depthWrite: false,
      polygonOffset: true, polygonOffsetFactor: -4, polygonOffsetUnits: -4,
    }),
  };
}

// The ground's patterns (M26 D): beyond DETAIL_NEAR m from the camera the
// pattern is more and more (up to DETAIL_FAR_MIX at DETAIL_FAR m) the same
// texture DETAIL_FAR_SCALE times as large, so it doesn't repeat visibly.
const DETAIL_NEAR = 20;
const DETAIL_FAR = 90;
const DETAIL_FAR_MIX = 0.6;
const DETAIL_FAR_SCALE = 0.23;

/// Lets the ground's material draw the pattern of its surface: each colour
/// channel of its texture is one pattern (brightness), and the `surface`
/// attribute says how much of each (track.js SURFACES).
function surfaced(material) {
  const f = (v) => v.toFixed(3);
  material.onBeforeCompile = (shader) => {
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nattribute vec3 surface;\nvarying vec3 vSurface;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvSurface = surface;");
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nvarying vec3 vSurface;")
      .replace("#include <map_fragment>", `#ifdef USE_MAP
	float detailFar = 0.0;
	#ifdef USE_FOG
		detailFar = smoothstep( ${f(DETAIL_NEAR)}, ${f(DETAIL_FAR)}, length( vFogRel ) ) * ${f(DETAIL_FAR_MIX)};
	#endif
	vec3 detail = mix( texture2D( map, vMapUv ).rgb, texture2D( map, vMapUv * ${f(DETAIL_FAR_SCALE)} ).rgb, detailFar );
	diffuseColor.rgb *= dot( detail, vSurface );
#endif`);
  };
  return material;
}

/// A canvas of `w` x `h` filled per pixel by f(x, y) -> brightness 0-1, or
/// [r, g, b] (a pattern a channel).
function dataTexture(w, h, f, aniso) {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d");
  const img = g.createImageData(w, h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const value = f(x, y);
      const rgb = typeof value === "number" ? [value, value, value] : value;
      const o = (y * w + x) * 4;
      for (let k = 0; k < 3; k++) img.data[o + k] = Math.max(0, Math.min(255, Math.round(rgb[k] * 255)));
      img.data[o + 3] = 255;
    }
  }
  g.putImageData(img, 0, 0);
  const t = new THREE.CanvasTexture(c);
  t.wrapS = THREE.RepeatWrapping;
  t.wrapT = THREE.RepeatWrapping;
  t.anisotropy = aniso;
  t.colorSpace = THREE.NoColorSpace; // brightness multiplier, not a colour
  return t;
}

/// Tileable value noise on a grid of `cells` across and `cellsV` along, 0-1.
function tileNoise(cells, seed, cellsV = cells) {
  const r = (i, j) => {
    let h = Math.imul(((i % cells) + cells) % cells, 73856093) ^ Math.imul(((j % cellsV) + cellsV) % cellsV, 19349663) ^ seed;
    h = Math.imul(h ^ (h >>> 13), 0x5bd1e995);
    return ((h ^ (h >>> 15)) >>> 0) / 4294967296;
  };
  return (u, v) => {
    const x = u * cells;
    const y = v * cellsV;
    const i = Math.floor(x);
    const j = Math.floor(y);
    const fx = x - i;
    const fy = y - j;
    const sx = fx * fx * (3 - 2 * fx);
    const sy = fy * fy * (3 - 2 * fy);
    const a = r(i, j) + (r(i + 1, j) - r(i, j)) * sx;
    const b = r(i, j + 1) + (r(i + 1, j + 1) - r(i, j + 1)) * sx;
    return a + (b - a) * sy;
  };
}

/// The ground beside the road, 6 m a tile: red grass (blades), green sand (wind ripples), blue snow (smooth, with glints).
function groundTexture(aniso) {
  const big = tileNoise(8, 1);
  const mid = tileNoise(32, 2);
  const fine = tileNoise(128, 3);
  const blades = tileNoise(256, 6, 24); // thin and long: blades
  const grain = tileNoise(256, 7);
  return dataTexture(256, 256, (x, y) => {
    const u = x / 256;
    const v = y / 256;
    const grass = 0.78 + big(u, v) * 0.08 + mid(u, v) * 0.08 + fine(u, v) * 0.08 +
      (blades(u, v) - 0.5) * 0.12 - (Math.random() < 0.04 ? 0.08 : 0);
    const ripple = Math.sin(Math.PI * 2 * (v * 14 + u * 2 + mid(u, v) * 0.9));
    const sand = 0.83 + ripple * 0.05 + big(u, v) * 0.06 + (grain(u, v) - 0.5) * 0.07;
    const snow = 0.9 + big(u, v) * 0.05 + mid(u, v) * 0.03 + (Math.random() < 0.012 ? 0.1 : 0);
    return [grass, sand, snow];
  }, aniso);
}

/// The road, across its width and 20 m along a tile: red dirt (hoof-worn
/// tracks, pebbles), green cobbles (in rows, each stone its own shade), blue
/// asphalt (fine grain, patches).
function roadTexture(aniso) {
  const big = tileNoise(4, 8);
  const mid = tileNoise(16, 4);
  const fine = tileNoise(64, 5);
  const grain = tileNoise(128, 9);
  return dataTexture(128, 512, (x, y) => {
    const u = x / 128;
    const v = y / 512;
    // Hoof-worn tracks along the middle of each lane.
    const fromMiddle = Math.abs(((u * 4) % 1) - 0.5); // 0 in a lane's middle, 0.5 at its edges
    const worn = Math.max(0, 1 - fromMiddle * 4) * 0.06;
    const pebble = Math.random() < 0.025 ? (Math.random() < 0.5 ? -0.12 : 0.06) : 0;
    const dirt = 0.84 + mid(u, v) * 0.08 + fine(u, v) * 0.08 - worn + pebble;
    // Cobbles: 32 across, 80 rows along, every other row moved half a stone.
    const row = Math.floor(v * 80);
    const cu = u * 32 + (row % 2) * 0.5;
    const cv = v * 80;
    const gap = Math.min(cu - Math.floor(cu), 1 - (cu - Math.floor(cu)), cv - row, 1 - (cv - row));
    const stone = 0.8 + ((Math.imul(Math.floor(cu) % 32, 7919) ^ Math.imul(row, 104729)) >>> 0) % 100 / 600;
    const cobble = gap < 0.12 ? 0.6 : stone + fine(u, v) * 0.05 - (0.2 - Math.min(0.2, gap)) * 0.3;
    const asphalt = 0.8 + big(u, v) * 0.05 + (grain(u, v) - 0.5) * 0.09 - worn * 0.5;
    return [dirt, cobble, asphalt];
  }, aniso);
}

/// A soft white spot: full in the middle, `half` as strong `at` of the way out, gone at the rim.
function spotTexture(at, half) {
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const g = c.getContext("2d");
  const grad = g.createRadialGradient(32, 32, 0, 32, 32, 32);
  grad.addColorStop(0, "rgba(255,255,255,1)");
  grad.addColorStop(at, `rgba(255,255,255,${half})`);
  grad.addColorStop(1, "rgba(255,255,255,0)");
  g.fillStyle = grad;
  g.fillRect(0, 0, 64, 64);
  return new THREE.CanvasTexture(c);
}

/// The glow round an orb.
export function glowTexture() {
  const t = spotTexture(0.25, 0.5);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
}
