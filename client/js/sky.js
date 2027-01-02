// Everything far away, built once and carried along with the camera: a sky
// dome lit by the sun, drifting clouds, two rings of mountains, and a wide
// plain below the valley so the horizon is never empty. The lights live here
// too, so the sun stays where the sky shows it, the air (the fog every
// material draws through, `installAir`) and the clouds' shadows on the land
// (`clouded`).

import * as THREE from "../vendor/three/three.module.js";
import { hash01, mix } from "./track.js";
import { FOG_NEAR, FOG_NEAR_RAIN, greyed, moodOf, weather } from "./weather.js";

// The sun's direction. The world never turns (the floating origin only moves
// it), so this is the same in the world and in the sky's own frame. A golden
// late-afternoon sun (M26 C, the user's choice): SUN_HEIGHT up (track.js
// SUN_UP is its sine), from the same side as before.
const SUN_HEIGHT = (25 * Math.PI) / 180;
const SUN_FROM = new THREE.Vector2(-0.45, -0.64).normalize();
export const SUN = new THREE.Vector3(SUN_FROM.x * Math.cos(SUN_HEIGHT), Math.sin(SUN_HEIGHT),
  SUN_FROM.y * Math.cos(SUN_HEIGHT));
/// Which way shadows fall on the ground (x, z; length 1), and how far they
/// reach per metre of height (about 2.1 m with the sun 25° up).
export const SHADOW_DIR = [-SUN.x / Math.hypot(SUN.x, SUN.z), -SUN.z / Math.hypot(SUN.x, SUN.z)];
export const SHADOW_REACH = Math.hypot(SUN.x, SUN.z) / SUN.y;
const CLOUDS = 16;
// Their shapes, one after another round the sky (M39 E; one for all until
// then): how many puffs, how big (times), how far up and down they lie and
// how high they heap up in the middle (texels), where the heap is (1: in the
// middle, less: toward the right, more: the left), how long the cloud is and
// how tall for that (times). Fair-weather heaps, long flat banks, a tall
// one, small torn ones.
const CLOUD_SHAPES = [
  { puffs: 14, puff: 1, spread: 24, heap: 14, lean: 1, size: 1, flat: 1 },
  { puffs: 18, puff: 0.55, spread: 10, heap: 3, lean: 1, size: 1.35, flat: 0.6 },
  { puffs: 20, puff: 0.85, spread: 22, heap: 24, lean: 1.6, size: 0.9, flat: 1.5 },
  { puffs: 9, puff: 0.6, spread: 34, heap: 6, lean: 0.7, size: 0.6, flat: 0.9 },
];
const CLOUD_DRIFT = 0.003; // rad/s the clouds drift round (about 2.5 m/s at their distance)
const CAMERA_UP = 5; // m the camera rides above the road (cameras.js CAMERA_HEIGHT)
// Fog (M24 A): thinner high up, so the valley floor is hazier than the tops of
// its walls; the fog's amount f becomes f^AIR_HIGH from AIR_LOW to AIR_TOP m
// above the road (still 1 at the far end, so the world's edge stays hidden).
const AIR_LOW = 10;
const AIR_TOP = 120;
const AIR_HIGH = 1.5;
const AIR_SUN = 3; // how narrow the warm glow toward the sun is (a power)
// Cloud shadows (M26 C; Medium and High): a tiling noise CLOUD_TILE m across
// (cloudNoise, CLOUD_SIZE² texels) drifts with the wind at CLOUD_WIND m/s
// (x, z); where it is over CLOUD_FROM the sun fades, to CLOUD_SHADE less of
// it at CLOUD_TO and over.
const CLOUD_TILE = 1200;
const CLOUD_SIZE = 128;
const CLOUD_WIND = [3.2, 2.4];
export const CLOUD_FROM = 0.58; // about a third of the land in some shade
export const CLOUD_TO = 0.65; // about a sixth in full shade
const CLOUD_SHADE = 0.5;
// The shade's sky light (the hemisphere's colour): this much white in the
// sky's top colour; less is bluer shade.
const SHADE_WHITE = 0.4;
// Mountains (M26 D): lit once by the sun (it never moves): MOUNTAIN_SHADE
// of the light on faces turned from it, up to MOUNTAIN_SHADE + MOUNTAIN_SUN
// facing it; sunny faces warmer, shaded ones cooler (multipliers).
const MOUNTAIN_SHADE = 0.62;
const MOUNTAIN_SUN = 0.6;
const MOUNTAIN_WARM = [1.06, 1.0, 0.9];
const MOUNTAIN_COOL = [0.92, 0.97, 1.08];
// A tree line on the near mountains' lower slopes: TREE_SPOTS places round
// the ring, each a clump of up to 5 trees TREE_TALL m tall where the hills
// are wooded (track.js treesAt decides how many show).
const TREE_SPOTS = 240;
const TREE_TALL = 16;
// A mountain ring's rows from the foot (nearest) to the crest and just
// behind it: how far in front of its radius (share of its depth), how high
// (share of the peak; below 0: the foot, out of sight), how light the air
// makes them.
const ROWS = [[1, -0.5, 0.72], [0.62, 0.28, 0.8], [0.3, 0.62, 0.88], [0, 1, 0.96], [-0.4, 0.55, 0.96]];

/// Replaces three.js's fog with ours, for every material compiled from now
/// on: by real distance (not depth, so it doesn't shift as the camera turns
/// in a bend), thinner high up, and warmer and brighter toward the sun (not
/// in rain: the nearer the fog starts, the less). It mixes in the screen's
/// colours, after tone mapping, as three.js's own does.
export function installAir() {
  const sun = new THREE.Vector2(SUN.x, SUN.z).normalize();
  const f = (v) => v.toFixed(4);
  THREE.ShaderChunk.fog_pars_vertex = "#ifdef USE_FOG\n\tvarying vec3 vFogRel;\n#endif";
  // From the camera to this point, in the world's directions.
  THREE.ShaderChunk.fog_vertex = "#ifdef USE_FOG\n\tvFogRel = mvPosition.xyz * mat3( viewMatrix );\n#endif";
  THREE.ShaderChunk.fog_pars_fragment = `#ifdef USE_FOG
	uniform vec3 fogColor;
	varying vec3 vFogRel;
	#ifdef FOG_EXP2
		uniform float fogDensity;
	#else
		uniform float fogNear;
		uniform float fogFar;
	#endif
#endif`;
  THREE.ShaderChunk.fog_fragment = `#ifdef USE_FOG
	float fogDist = length( vFogRel );
	#ifdef FOG_EXP2
		float fogFactor = 1.0 - exp( - fogDensity * fogDensity * fogDist * fogDist );
	#else
		float fogFactor = smoothstep( fogNear, fogFar, fogDist );
	#endif
	fogFactor = pow( fogFactor, mix( 1.0, ${f(AIR_HIGH)}, smoothstep( ${f(AIR_LOW)}, ${f(AIR_TOP)}, vFogRel.y + ${f(CAMERA_UP)} ) ) );
	vec2 fogAcross = vFogRel.xz / max( length( vFogRel.xz ), 0.001 );
	float fogSun = pow( max( dot( fogAcross, vec2( ${f(sun.x)}, ${f(sun.y)} ) ), 0.0 ), ${f(AIR_SUN)} );
	#ifndef FOG_EXP2
		fogSun *= smoothstep( ${f(FOG_NEAR_RAIN)}, ${f(FOG_NEAR)}, fogNear );
	#endif
	vec3 fogGlow = min( fogColor * vec3( 1.12, 1.0, 0.84 ) + vec3( 0.07, 0.035, 0.0 ), vec3( 1.0 ) );
	gl_FragColor.rgb = mix( gl_FragColor.rgb, mix( fogColor, fogGlow, fogSun ), fogFactor );
#endif`;
}

/// What the clouds' shadows need in a shader (clouded): the noise and where
/// it lies now (Sky.moveCloudShadows).
export const cloudShadows = { map: { value: null }, shift: { value: new THREE.Vector2() } };

/// Gives `shader` the function `skyMirror(vec3 way, float sharp, float
/// glint)`: the light from the sky that way (a direction in the world), as it
/// is now, with the sun's glint in it: `glint` times its colour, the higher
/// `sharp` the smaller. For wet roads and rivers, where USE_MIRROR is set
/// (graphics.js mirror).
export function mirrorsSky(shader) {
  const f = (v) => v.toFixed(4);
  Object.assign(shader.uniforms, { skyTop: weather.skyTop, skyHorizon: weather.skyHorizon, skySun: weather.skySun,
    skyClear: weather.clear });
  shader.fragmentShader = shader.fragmentShader.replace("#include <common>", `#include <common>
#ifdef USE_MIRROR
uniform vec3 skyTop;
uniform vec3 skyHorizon;
uniform vec3 skySun;
uniform float skyClear;
vec3 skyMirror( vec3 way, float sharp, float glint ) {
	float toSun = max( dot( way, vec3( ${f(SUN.x)}, ${f(SUN.y)}, ${f(SUN.z)} ) ), 0.0 );
	return mix( skyHorizon, skyTop, sqrt( max( way.y, 0.0 ) ) )
		+ skySun * skyClear * ( pow( toSun, sharp ) * glint + pow( toSun, 8.0 ) * 0.15 );
}
#endif`);
}

/// Lets the clouds' shadows fall on what `material` draws when its define
/// USE_CLOUDS is set (setDefine): less sun under them, the sky light stays.
/// Keeps the material's own changes to its shader.
export function clouded(material) {
  const before = material.onBeforeCompile;
  const key = material.customProgramCacheKey();
  const f = (v) => v.toFixed(4);
  material.onBeforeCompile = (shader, renderer) => {
    before.call(material, shader, renderer);
    shader.uniforms.cloudMap = cloudShadows.map;
    shader.uniforms.cloudShift = cloudShadows.shift;
    shader.uniforms.cloudAmount = weather.clouds;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\n#ifdef USE_CLOUDS\nvarying vec2 vCloudAt;\n#endif")
      .replace("#include <project_vertex>", `#include <project_vertex>
#ifdef USE_CLOUDS
vCloudAt = cameraPosition.xz + ( mvPosition.xyz * mat3( viewMatrix ) ).xz;
#endif`);
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", `#include <common>
#ifdef USE_CLOUDS
varying vec2 vCloudAt;
uniform sampler2D cloudMap;
uniform vec2 cloudShift;
uniform float cloudAmount;
#endif`)
      .replace("#include <lights_fragment_end>", `#include <lights_fragment_end>
#ifdef USE_CLOUDS
float cloud = texture2D( cloudMap, ( vCloudAt + cloudShift ) * ${f(1 / CLOUD_TILE)} ).r;
reflectedLight.directDiffuse *= 1.0 - ${f(CLOUD_SHADE)} * cloudAmount * smoothstep( ${f(CLOUD_FROM)}, ${f(CLOUD_TO)}, cloud );
#endif`);
  };
  material.customProgramCacheKey = () => `${key}|clouds`;
  return material;
}

/// Turns what `define` stands for in the shaders of these materials on or
/// off: USE_CLOUDS (the clouds' shadows: clouded), USE_MIRROR (the sky in
/// what is wet: mirrorsSky). Each kind of their shaders is built once and kept.
export function setDefine(materials, define, on) {
  for (const m of materials) {
    if ((m.defines?.[define] !== undefined) === on) continue;
    m.defines = { ...m.defines };
    if (on) m.defines[define] = "";
    else delete m.defines[define];
    m.needsUpdate = true;
  }
}

/// Soft, tiling cloud cover (0-255 a texel, size × size): value noise in
/// three sizes, the same on both edges so the land sees no seam.
export function cloudNoise(size) {
  const out = new Uint8Array(size * size);
  const corner = (i, j, cells, salt) => hash01(((i % cells) * cells + (j % cells)) * 7 + salt);
  const smooth = (t) => t * t * (3 - 2 * t);
  const noise = (u, v, cells, salt) => {
    const i = Math.floor(u);
    const j = Math.floor(v);
    const a = smooth(u - i);
    const b = smooth(v - j);
    const top = corner(i, j, cells, salt) * (1 - a) + corner(i + 1, j, cells, salt) * a;
    const bottom = corner(i, j + 1, cells, salt) * (1 - a) + corner(i + 1, j + 1, cells, salt) * a;
    return top * (1 - b) + bottom * b;
  };
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let n = 0;
      for (const [cells, weight, salt] of [[4, 0.55, 911], [8, 0.3, 1733], [16, 0.15, 2591]]) {
        n += weight * noise((x / size) * cells, (y / size) * cells, cells, salt);
      }
      out[y * size + x] = Math.round(n * 255);
    }
  }
  return out;
}

export class Sky {
  constructor(scene) {
    this.group = new THREE.Group(); // follows the camera, turns with the loop
    scene.add(this.group);

    this.dome = new THREE.Mesh(new THREE.SphereGeometry(2000, 32, 16), new THREE.ShaderMaterial({
      uniforms: {
        top: weather.skyTop,
        horizon: weather.skyHorizon,
        sun: { value: SUN },
        sunColor: weather.skySun,
        clear: weather.clear,
      },
      vertexShader: `
        varying vec3 vDir;
        void main() {
          vDir = position;
          gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
          gl_Position.z = gl_Position.w; // on the far plane
        }`,
      // A sky lit by the sun (M26 C), in the region's colours: deeper blue
      // overhead, paler low down, a warm glow along the horizon under the sun
      // and a cooler, dimmer one opposite; then the disc, its halo and a
      // wide haze round it. Rain clouds hide the sun and all it does (`clear`).
      fragmentShader: `
        uniform vec3 top;
        uniform vec3 horizon;
        uniform vec3 sun;
        uniform vec3 sunColor;
        uniform float clear;
        varying vec3 vDir;
        void main() {
          vec3 d = normalize(vDir);
          float up = max(d.y, 0.0);
          vec3 c = mix(horizon, top, pow(up, 0.5));
          c = mix(c, top * vec3(0.75, 0.85, 1.0), smoothstep(0.3, 1.0, up) * 0.6);
          float low = pow(1.0 - up, 3.0);
          float toward = dot(normalize(d.xz + vec2(1e-5)), normalize(sun.xz));
          c = mix(c, c * 0.55 + sunColor * vec3(0.62, 0.45, 0.25), low * pow(max(toward, 0.0), 3.0) * 0.6 * clear);
          c *= 1.0 - 0.1 * low * max(-toward, 0.0);
          float s = max(dot(d, sun), 0.0);
          c += sunColor * clear * (pow(s, 900.0) * 4.0 + pow(s, 80.0) * 0.35 + pow(s, 10.0) * 0.25 + pow(s, 3.0) * 0.08);
          gl_FragColor = vec4(c, 1.0);
          #include <tonemapping_fragment>
          #include <colorspace_fragment>
        }`,
      side: THREE.BackSide,
      depthWrite: false,
    }));
    // Drawn after everything solid, so its costly pixels are worked out only
    // where nothing covers it (the clouds, see-through, come after it anyway).
    this.dome.renderOrder = 10;
    this.dome.frustumCulled = false;
    this.group.add(this.dome);

    this.far = this.ridge(1500, 140, 340, 3, 260);
    this.near = this.ridge(1050, 50, 170, 11, 150);
    this.treeLine = this.trees(1050, 50, 170, 11, 150);
    this.group.add(this.far.mesh, this.near.mesh, this.treeLine);

    // Clouds drift round slowly, each at its own pace, lighter and warmer
    // toward the sun, greyer away from it (a material each for its colour).
    const cloudMaps = CLOUD_SHAPES.map(cloudTexture);
    this.clouds = [];
    for (let k = 0; k < CLOUDS; k++) {
      const material = new THREE.SpriteMaterial({ map: cloudMaps[k % CLOUD_SHAPES.length], transparent: true, depthWrite: false, fog: false });
      const cloud = new THREE.Sprite(material);
      const { size, flat } = CLOUD_SHAPES[k % CLOUD_SHAPES.length];
      const w = (260 + hash01(k * 5 + 3) * 300) * size;
      cloud.scale.set(w, w * 0.35 * flat, 1);
      cloud.renderOrder = -4;
      this.group.add(cloud);
      this.clouds.push({
        sprite: cloud,
        angle: (k / CLOUDS) * Math.PI * 2 + hash01(k * 5) * 0.4,
        dist: 700 + hash01(k * 5 + 1) * 350,
        height: 170 + hash01(k * 5 + 2) * 170,
        pace: 0.6 + hash01(k * 5 + 4) * 0.8,
      });
    }
    this.drift(0);
    const map = new THREE.DataTexture(cloudNoise(CLOUD_SIZE), CLOUD_SIZE, CLOUD_SIZE, THREE.RedFormat);
    Object.assign(map, { wrapS: THREE.RepeatWrapping, wrapT: THREE.RepeatWrapping, magFilter: THREE.LinearFilter,
      minFilter: THREE.LinearMipmapLinearFilter, generateMipmaps: true, needsUpdate: true });
    cloudShadows.map.value = map;
    this.cloudTime = 0;

    // The wide plain far below the valley walls.
    this.plain = new THREE.Mesh(new THREE.CircleGeometry(3000, 48).rotateX(-Math.PI / 2),
      new THREE.MeshBasicMaterial({ color: 0x888888 }));
    this.plain.renderOrder = -6;
    scene.add(this.plain);

    // Colours and strengths come from the region (track.js LIGHTS).
    this.hemi = new THREE.HemisphereLight(0xffffff, 0x666666, 1.5);
    this.sun = new THREE.DirectionalLight(0xfff0d4, 3.0);
    scene.add(this.hemi, this.sun);
    this.palette = null;
  }

  /// A ring of mountains `radius` m away, peaks `low`-`high` m tall, `depth`
  /// m from foot to crest: faces with spurs and valleys, lit by the sun and
  /// lighter toward the top (vertex colours; the region's colour is the
  /// material's), the taller peaks under snow (`cap`: how much, when the
  /// region has snow caps). Each point has the light of the slope round it:
  /// with a light for each triangle the sunny side looked like broken glass.
  ridge(radius, low, high, salt, depth) {
    const n = 180;
    const rows = ROWS;
    const points = [];
    for (let i = 0; i <= n; i++) {
      const a = (i / n) * Math.PI * 2;
      points.push(rows.map(([inward, , air], k) => {
        const r = radius - inward * depth;
        const y = this.rowHeight(a, k, low, high, salt);
        const snowy = Math.max(0, Math.min(1, (y - low - 0.45 * (high - low)) / (0.35 * (high - low))));
        return { x: Math.cos(a) * r, y, z: Math.sin(a) * r, air, cap: snowy };
      }));
    }
    const pos = [];
    const col = [];
    const cap = [];
    const along = new THREE.Vector3();
    const up = new THREE.Vector3();
    const normal = new THREE.Vector3();
    points.forEach((column, i) => column.forEach((p, k) => {
      const [before, after] = [points[(i + n - 1) % n][k], points[(i + 1) % n][k]];
      const [below, above] = [column[Math.max(0, k - 1)], column[Math.min(rows.length - 1, k + 1)]];
      along.subVectors(after, before);
      up.subVectors(above, below);
      normal.crossVectors(along, up).normalize();
      if (normal.y < 0) normal.negate(); // the ground's upper side
      const sun = Math.max(0, normal.dot(SUN));
      const light = p.air * (MOUNTAIN_SHADE + MOUNTAIN_SUN * sun);
      p.color = mix(MOUNTAIN_COOL, MOUNTAIN_WARM, Math.min(1, sun * 1.5)).map((v) => v * light);
    }));
    const tri = (...corners) => {
      for (const v of corners) {
        pos.push(v.x, v.y, v.z);
        col.push(...v.color);
        cap.push(v.cap);
      }
    };
    for (let i = 0; i < n; i++) {
      for (let k = 0; k < rows.length - 1; k++) {
        const [a, b, c, d] = [points[i][k], points[i + 1][k], points[i + 1][k + 1], points[i][k + 1]];
        tri(a, b, c);
        tri(a, c, d);
      }
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
    g.setAttribute("color", new THREE.Float32BufferAttribute(col, 3));
    g.setAttribute("cap", new THREE.Float32BufferAttribute(cap, 1));
    const material = new THREE.MeshBasicMaterial({ vertexColors: true, fog: false, side: THREE.DoubleSide });
    const snow = { color: { value: new THREE.Color() }, amount: { value: 0 } };
    material.onBeforeCompile = (shader) => {
      shader.uniforms.capColor = snow.color;
      shader.uniforms.capAmount = snow.amount;
      shader.vertexShader = shader.vertexShader
        .replace("#include <color_pars_vertex>", "#include <color_pars_vertex>\nattribute float cap;\nvarying float vCap;")
        .replace("#include <color_vertex>", "#include <color_vertex>\nvCap = cap;");
      // Snow keeps the light and shade of the face it lies on.
      shader.fragmentShader = shader.fragmentShader
        .replace("#include <color_pars_fragment>",
          "#include <color_pars_fragment>\nvarying float vCap;\nuniform vec3 capColor;\nuniform float capAmount;")
        .replace("#include <color_fragment>",
          "vec3 faceLight = vColor.rgb;\n#include <color_fragment>\ndiffuseColor.rgb = mix( diffuseColor.rgb, capColor * faceLight, vCap * capAmount );");
    };
    const mesh = new THREE.Mesh(g, material);
    mesh.renderOrder = -5;
    mesh.frustumCulled = false;
    return { mesh, snow };
  }

  /// How high row k (ROWS) of a ring of mountains lies at angle `a`: spurs
  /// and valleys down the face, each middle row wandering a little.
  rowHeight(a, k, low, high, salt) {
    const up = ROWS[k][1];
    if (up < 0) return -80;
    const wobble = k > 0 && k < 3 ? 0.16 * Math.sin(a * 23 + salt * 2 + k * 1.7) + 0.1 * Math.sin(a * 41 + k) : 0;
    return this.peakAt(a, low, high, salt) * (up + wobble * (1 - up));
  }

  /// The peak height of a ring of mountains (`low`-`high` m) at angle `a`.
  peakAt(a, low, high, salt) {
    const u = a + salt;
    const r = 0.5 + 0.28 * Math.sin(u * 3 + salt) + 0.14 * Math.sin(u * 7 + 1.3 * salt) +
      0.08 * Math.sin(u * 17 + 0.4 * salt);
    return low + (high - low) * Math.max(0, Math.min(1, r));
  }

  /// The tree line on a ring of mountains (as `ridge` builds it): clumps of
  /// dark pointed trees on its lower slopes, each facing the middle. Each
  /// vertex's `wood` (0-1) says how wooded the hills must be for it to show.
  trees(radius, low, high, salt, depth) {
    const pos = [];
    const wood = [];
    for (let k = 0; k < TREE_SPOTS; k++) {
      const a = ((k + hash01(k * 3 + salt)) / TREE_SPOTS) * Math.PI * 2;
      const need = hash01(k * 3 + salt + 1);
      for (let t = 0; t < 5; t++) {
        const at = a + (t - 2) * 0.0035 + (hash01(k * 11 + t) - 0.5) * 0.003;
        // On the lower slope, between rows 1 and 2, a little sunk into it.
        const u = hash01(k * 13 + t) * 0.6;
        const r = radius - (ROWS[1][0] + (ROWS[2][0] - ROWS[1][0]) * u) * depth;
        const y1 = this.rowHeight(at, 1, low, high, salt);
        const y = y1 + (this.rowHeight(at, 2, low, high, salt) - y1) * u - 3;
        const tall = TREE_TALL * (0.7 + hash01(k * 17 + t) * 0.6);
        const half = tall * 0.28;
        const [cx, cz] = [Math.cos(at) * r, Math.sin(at) * r];
        const [sx, sz] = [-Math.sin(at) * half, Math.cos(at) * half]; // across, facing the middle
        pos.push(cx - sx, y, cz - sz, cx + sx, y, cz + sz, cx, y + tall, cz);
        const show = Math.min(1, need + t * 0.12);
        wood.push(show, show, show);
      }
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
    g.setAttribute("wood", new THREE.Float32BufferAttribute(wood, 1));
    const material = new THREE.MeshBasicMaterial({ fog: false, side: THREE.DoubleSide });
    const wooded = { value: 0 };
    material.onBeforeCompile = (shader) => {
      shader.uniforms.wooded = wooded;
      // Trees the hills are not wooded enough for fold away to nothing.
      shader.vertexShader = shader.vertexShader
        .replace("#include <common>", "#include <common>\nattribute float wood;\nuniform float wooded;")
        .replace("#include <begin_vertex>", "#include <begin_vertex>\nif ( wood > wooded ) transformed = vec3( 0.0 );");
    };
    const mesh = new THREE.Mesh(g, material);
    mesh.renderOrder = -4.5;
    mesh.frustumCulled = false;
    mesh.userData.wooded = wooded;
    return mesh;
  }

  /// Moves the clouds on by `dt` seconds and lights each by where it is
  /// against the sun.
  drift(dt) {
    const sunX = SUN.x / Math.hypot(SUN.x, SUN.z);
    const sunZ = SUN.z / Math.hypot(SUN.x, SUN.z);
    const base = this.cloudBase ?? [255, 255, 255];
    const clear = weather.clear.value;
    for (const c of this.clouds) {
      c.angle += dt * CLOUD_DRIFT * c.pace;
      const x = Math.cos(c.angle);
      const z = Math.sin(c.angle);
      c.sprite.position.set(x * c.dist, c.height, z * c.dist);
      const toward = x * sunX + z * sunZ; // -1 (away from the sun) to 1
      const tint = toward > 0 ? mix(base, [255, 228, 186], toward * 0.75 * clear)
        : mix(base, [200, 210, 228], -toward * 0.5 * clear);
      c.sprite.material.color.setRGB(tint[0] / 255, tint[1] / 255, tint[2] / 255, THREE.SRGBColorSpace);
    }
  }

  /// Moves the clouds' shadows on by `dt` seconds, for a camera whose origin
  /// is at `origin` (x, z) in the world (the noise stays put on the land).
  moveCloudShadows(origin, dt) {
    this.cloudTime += dt;
    const wrap = (v) => ((v % CLOUD_TILE) + CLOUD_TILE) % CLOUD_TILE;
    cloudShadows.shift.value.set(wrap(origin.x - CLOUD_WIND[0] * this.cloudTime),
      wrap(origin.z - CLOUD_WIND[1] * this.cloudTime));
  }

  /// Follows the camera at (x, y, z); `yaw` is how far the loop's copies
  /// have turned the world so far; `ground` the plain's height; `pal` the
  /// region palette here (sRGB); fog gets its colour; `wooded`: how wooded
  /// the far hills are (track.js treesAt); `rain`: how hard it rains (0-1).
  update(x, y, z, yaw, ground, pal, fog, wooded = 0, rain = 0) {
    this.group.position.set(x, ground - 30, z);
    this.group.rotation.y = yaw;
    this.dome.position.y = y - (ground - 30);
    this.plain.position.set(x, ground - 30, z);
    // The sun light's place (and its shadow's) is the renderer's: placeSun.
    this.treeLine.userData.wooded.value = wooded;
    if (pal === this.palette && rain === this.rain) return;
    this.palette = pal;
    this.rain = rain;
    const mood = moodOf(rain);
    // Under rain clouds everything far off is greyer, and deeper in the haze.
    const p = { ...pal.srgb };
    for (const name of ["skyTop", "skyHorizon", "fog", "ridgeFar", "ridgeNear", "snow"]) p[name] = greyed(p[name], rain);
    const haze = (c, amount) => mix(c, p.fog, amount + (1 - amount) * 0.5 * rain);
    const set = (color, c) => color.setRGB(c[0] / 255, c[1] / 255, c[2] / 255, THREE.SRGBColorSpace);
    set(weather.skyTop.value, p.skyTop);
    set(weather.skyHorizon.value, p.skyHorizon);
    // The far ring paler and bluer than the near one: more air between.
    set(this.far.mesh.material.color, haze(mix(p.ridgeFar, p.skyTop, 0.3), 0.5));
    set(this.near.mesh.material.color, haze(p.ridgeNear, 0.4));
    set(this.treeLine.material.color, haze(mix(p.bush, [40, 50, 40], 0.45), 0.45));
    const light = pal.light;
    set(this.far.snow.color.value, haze(p.snow, 0.35));
    set(this.near.snow.color.value, haze(p.snow, 0.25));
    this.far.snow.amount.value = light.snowCaps;
    this.near.snow.amount.value = light.snowCaps;
    set(this.plain.material.color, haze(p.grassA, 0.5));
    this.cloudBase = greyed(mix([255, 255, 255], pal.srgb.skyHorizon, 0.25), rain);
    this.drift(0);
    set(fog.color, p.fog);
    set(this.hemi.color, mix(p.skyTop, [255, 255, 255], SHADE_WHITE));
    set(this.hemi.groundColor, mix(p.grassA, [120, 110, 100], 0.4));
    this.hemi.intensity = light.sky * mood.sky;
    set(this.sun.color, greyed(light.sun, rain));
    this.sun.intensity = light.sunStrength * mood.sun;
    set(weather.skySun.value, light.sun);
  }
}

/// A soft white cloud on a transparent canvas.
/// `shape` (CLOUD_SHAPES), number `n` of them: round puffs along its length.
function cloudTexture(shape, n) {
  const c = document.createElement("canvas");
  c.width = 256;
  c.height = 96;
  const g = c.getContext("2d");
  for (let k = 0; k < shape.puffs; k++) {
    const u = hash01(k * 3 + 100 + n * 61);
    const x = 40 + u * 176;
    const y = 52 + (hash01(k * 3 + 101 + n * 61) - 0.5) * shape.spread - Math.sin(u ** shape.lean * Math.PI) * shape.heap;
    const r = (18 + hash01(k * 3 + 102 + n * 61) * 22) * shape.puff;
    const grad = g.createRadialGradient(x, y, 0, x, y, r);
    grad.addColorStop(0, "rgba(255,255,255,0.75)");
    grad.addColorStop(1, "rgba(255,255,255,0)");
    g.fillStyle = grad;
    g.fillRect(x - r, y - r, r * 2, r * 2);
  }
  // Lit from above: the undersides greyer.
  g.globalCompositeOperation = "source-atop";
  const shade = g.createLinearGradient(0, 24, 0, 92);
  shade.addColorStop(0, "rgba(150,160,178,0)");
  shade.addColorStop(1, "rgba(150,160,178,0.45)");
  g.fillStyle = shade;
  g.fillRect(0, 0, c.width, c.height);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
}
