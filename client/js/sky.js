// Everything far away, built once and carried along with the camera: a
// gradient sky dome with a sun, drifting clouds, two rings of mountains, and
// a wide plain below the valley so the horizon is never empty. The lights
// live here too, so the sun stays where the sky shows it, and the air (the
// fog every material draws through, `installAir`).

import * as THREE from "../vendor/three/three.module.js";
import { hash01, mix } from "./track.js";

// The sun's direction. The world never turns (the floating origin only moves
// it), so this is the same in the world and in the sky's own frame.
export const SUN = new THREE.Vector3(-0.45, 0.62, -0.64).normalize();
/// Which way shadows fall on the ground (x, z; length 1), and how far they
/// reach per metre of height (the sun is about 38° up).
export const SHADOW_DIR = [-SUN.x / Math.hypot(SUN.x, SUN.z), -SUN.z / Math.hypot(SUN.x, SUN.z)];
export const SHADOW_REACH = Math.hypot(SUN.x, SUN.z) / SUN.y;
const CLOUDS = 16;
const CLOUD_DRIFT = 0.003; // rad/s the clouds drift round (about 2.5 m/s at their distance)
const CAMERA_UP = 5; // m the camera rides above the road (render.js CAMERA_HEIGHT)
// Fog (M24 A): thinner high up, so the valley floor is hazier than the tops of
// its walls; the fog's amount f becomes f^AIR_HIGH from AIR_LOW to AIR_TOP m
// above the road (still 1 at the far end, so the world's edge stays hidden).
const AIR_LOW = 10;
const AIR_TOP = 120;
const AIR_HIGH = 1.5;
const AIR_SUN = 4; // how narrow the warm glow toward the sun is (a power)

/// Replaces three.js's fog with ours, for every material compiled from now
/// on: by real distance (not depth, so it doesn't shift as the camera turns
/// in a bend), thinner high up, and warmer and brighter toward the sun. It
/// mixes in the screen's colours, after tone mapping, as three.js's own does.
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
	vec3 fogGlow = min( fogColor * vec3( 1.1, 1.04, 0.92 ) + vec3( 0.05, 0.035, 0.01 ), vec3( 1.0 ) );
	gl_FragColor.rgb = mix( gl_FragColor.rgb, mix( fogColor, fogGlow, fogSun ), fogFactor );
#endif`;
}

export class Sky {
  constructor(scene) {
    this.group = new THREE.Group(); // follows the camera, turns with the loop
    scene.add(this.group);

    this.dome = new THREE.Mesh(new THREE.SphereGeometry(2000, 32, 16), new THREE.ShaderMaterial({
      uniforms: {
        top: { value: new THREE.Color() },
        horizon: { value: new THREE.Color() },
        sun: { value: SUN },
        sunColor: { value: new THREE.Color() },
      },
      vertexShader: `
        varying vec3 vDir;
        void main() {
          vDir = position;
          gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
          gl_Position.z = gl_Position.w; // on the far plane
        }`,
      fragmentShader: `
        uniform vec3 top;
        uniform vec3 horizon;
        uniform vec3 sun;
        uniform vec3 sunColor;
        varying vec3 vDir;
        void main() {
          vec3 d = normalize(vDir);
          vec3 c = mix(horizon, top, pow(max(d.y, 0.0), 0.5));
          float s = max(dot(d, sun), 0.0);
          // The disc, a halo round it and a wide, soft glow.
          c += sunColor * (pow(s, 600.0) * 3.0 + pow(s, 60.0) * 0.3 + pow(s, 8.0) * 0.2 + s * s * 0.05);
          gl_FragColor = vec4(c, 1.0);
          #include <tonemapping_fragment>
          #include <colorspace_fragment>
        }`,
      side: THREE.BackSide,
      depthWrite: false,
    }));
    this.dome.renderOrder = -10;
    this.dome.frustumCulled = false;
    this.group.add(this.dome);

    this.far = this.ridge(1500, 140, 340, 3);
    this.near = this.ridge(1050, 50, 170, 11);
    this.group.add(this.far.mesh, this.near.mesh);

    // Clouds drift round slowly, each at its own pace, lighter and warmer
    // toward the sun, greyer away from it (a material each for its colour).
    const cloudMap = cloudTexture();
    this.clouds = [];
    for (let k = 0; k < CLOUDS; k++) {
      const material = new THREE.SpriteMaterial({ map: cloudMap, transparent: true, depthWrite: false, fog: false });
      const cloud = new THREE.Sprite(material);
      const w = 260 + hash01(k * 5 + 3) * 300;
      cloud.scale.set(w, w * 0.35, 1);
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

  /// A ring of mountains `radius` m away, peaks `low`-`high` m tall.
  ridge(radius, low, high, salt) {
    const n = 180;
    const pos = [];
    const col = [];
    const cap = [];
    const index = [];
    for (let i = 0; i <= n; i++) {
      const a = (i / n) * Math.PI * 2;
      const u = a + salt;
      const r = 0.5 + 0.28 * Math.sin(u * 3 + salt) + 0.14 * Math.sin(u * 7 + 1.3 * salt) +
        0.08 * Math.sin(u * 17 + 0.4 * salt);
      const h = low + (high - low) * Math.max(0, Math.min(1, r));
      const x = Math.cos(a) * radius;
      const z = Math.sin(a) * radius;
      // Foot, shoulder and peak; lighter towards the top, and the taller
      // peaks under snow (cap: how much, when the region has snow caps).
      const snowy = Math.max(0, Math.min(1, (h - low - 0.45 * (high - low)) / (0.35 * (high - low))));
      for (const [y, c, s] of [[-80, 0.72, 0], [h * 0.7, 0.86, 0], [h, h > high * 0.8 ? 1 : 0.94, snowy]]) {
        pos.push(x, y, z);
        col.push(c, c, c);
        cap.push(s);
      }
    }
    for (let i = 0; i < n; i++) {
      for (let j = 0; j < 2; j++) {
        const a = i * 3 + j;
        const b = a + 3;
        index.push(a, b, b + 1, a, b + 1, a + 1);
      }
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
    g.setAttribute("color", new THREE.Float32BufferAttribute(col, 3));
    g.setAttribute("cap", new THREE.Float32BufferAttribute(cap, 1));
    g.setIndex(index);
    const material = new THREE.MeshBasicMaterial({ vertexColors: true, fog: false, side: THREE.DoubleSide });
    const snow = { color: { value: new THREE.Color() }, amount: { value: 0 } };
    material.onBeforeCompile = (shader) => {
      shader.uniforms.capColor = snow.color;
      shader.uniforms.capAmount = snow.amount;
      shader.vertexShader = shader.vertexShader
        .replace("#include <color_pars_vertex>", "#include <color_pars_vertex>\nattribute float cap;\nvarying float vCap;")
        .replace("#include <color_vertex>", "#include <color_vertex>\nvCap = cap;");
      shader.fragmentShader = shader.fragmentShader
        .replace("#include <color_pars_fragment>",
          "#include <color_pars_fragment>\nvarying float vCap;\nuniform vec3 capColor;\nuniform float capAmount;")
        .replace("#include <color_fragment>",
          "#include <color_fragment>\ndiffuseColor.rgb = mix( diffuseColor.rgb, capColor, vCap * capAmount );");
    };
    const mesh = new THREE.Mesh(g, material);
    mesh.renderOrder = -5;
    mesh.frustumCulled = false;
    return { mesh, snow };
  }

  /// Moves the clouds on by `dt` seconds and lights each by where it is
  /// against the sun.
  drift(dt) {
    const sunX = SUN.x / Math.hypot(SUN.x, SUN.z);
    const sunZ = SUN.z / Math.hypot(SUN.x, SUN.z);
    const base = this.cloudBase ?? [255, 255, 255];
    for (const c of this.clouds) {
      c.angle += dt * CLOUD_DRIFT * c.pace;
      const x = Math.cos(c.angle);
      const z = Math.sin(c.angle);
      c.sprite.position.set(x * c.dist, c.height, z * c.dist);
      const toward = x * sunX + z * sunZ; // -1 (away from the sun) to 1
      const tint = toward > 0 ? mix(base, [255, 246, 226], toward * 0.7) : mix(base, [208, 216, 230], -toward * 0.5);
      c.sprite.material.color.setRGB(tint[0] / 255, tint[1] / 255, tint[2] / 255, THREE.SRGBColorSpace);
    }
  }

  /// Follows the camera at (x, y, z); `yaw` is how far the loop's copies
  /// have turned the world so far; `ground` the plain's height; `pal` the
  /// region palette here (sRGB); fog gets its colour.
  update(x, y, z, yaw, ground, pal, fog) {
    this.group.position.set(x, ground - 30, z);
    this.group.rotation.y = yaw;
    this.dome.position.y = y - (ground - 30);
    this.plain.position.set(x, ground - 30, z);
    const dir = SUN.clone().applyAxisAngle(new THREE.Vector3(0, 1, 0), yaw);
    this.sun.position.copy(dir);
    if (pal === this.palette) return;
    this.palette = pal;
    const p = pal.srgb;
    const set = (color, c) => color.setRGB(c[0] / 255, c[1] / 255, c[2] / 255, THREE.SRGBColorSpace);
    const u = this.dome.material.uniforms;
    set(u.top.value, p.skyTop);
    set(u.horizon.value, p.skyHorizon);
    // The far ring paler and bluer than the near one: more air between.
    set(this.far.mesh.material.color, mix(mix(p.ridgeFar, p.skyTop, 0.3), p.fog, 0.5));
    set(this.near.mesh.material.color, mix(p.ridgeNear, p.fog, 0.4));
    const light = pal.light;
    set(this.far.snow.color.value, mix(p.snow, p.fog, 0.35));
    set(this.near.snow.color.value, mix(p.snow, p.fog, 0.25));
    this.far.snow.amount.value = light.snowCaps;
    this.near.snow.amount.value = light.snowCaps;
    set(this.plain.material.color, mix(p.grassA, p.fog, 0.5));
    this.cloudBase = mix([255, 255, 255], p.skyHorizon, 0.25);
    this.drift(0);
    set(fog.color, p.fog);
    set(this.hemi.color, mix(p.skyTop, [255, 255, 255], 0.55));
    set(this.hemi.groundColor, mix(p.grassA, [120, 110, 100], 0.4));
    this.hemi.intensity = light.sky;
    set(this.sun.color, light.sun);
    this.sun.intensity = light.sunStrength;
    set(u.sunColor.value, light.sun);
  }
}

/// A soft white cloud on a transparent canvas.
function cloudTexture() {
  const c = document.createElement("canvas");
  c.width = 256;
  c.height = 96;
  const g = c.getContext("2d");
  for (let k = 0; k < 14; k++) {
    const x = 40 + hash01(k * 3 + 100) * 176;
    const y = 52 + (hash01(k * 3 + 101) - 0.5) * 24 - Math.sin(((x - 40) / 176) * Math.PI) * 14;
    const r = 18 + hash01(k * 3 + 102) * 22;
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
