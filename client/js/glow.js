// Glow (M26 F, High only): a soft bloom round what is brightest on screen
// (the sun and the sky round it, orbs, spells, neon, white
// cloud tops) and a light vignette. It works on the finished picture: the
// frame is copied, its brightest parts picked out at half size, blurred there
// and again at a quarter size, and added back over the copy, darkened a
// little toward the corners. The picture itself is drawn as on every other
// level, so High looks the same as Medium underneath the glow.
//
// On top of it (M48 F): rays of light from the sun, past what stands before
// it, when it is in the picture or just outside; and each region's own light
// colour tone.

import * as THREE from "../vendor/three/three.module.js";

// The bright part: from GLOW_FROM of the brightest channel up to full, a
// little more for saturated colours (orbs, neon) than for white.
export const GLOW_FROM = 0.9;
const GLOW_COLOURFUL = 0.35;
// How much of the half-size and quarter-size blur is added back.
const GLOW_NEAR = 0.45;
const GLOW_WIDE = 0.35;
// The corners are this much darker (none in the middle half of the screen).
const VIGNETTE = 0.18;

// Sun rays: what is bright within RAYS_FROM of the sun (in picture heights)
// is drawn out away from it, over RAYS_REACH of the way to the sun, in two
// passes of RAYS_TAPS samples (the second between those of the first). They
// fade as the sun leaves the picture, gone RAYS_OUT heights outside it.
const RAYS = 0.5; // how much of them is added
const RAYS_COLOR = [1, 0.84, 0.58];
const RAYS_FROM = 0.5;
const RAYS_REACH = 0.85;
const RAYS_TAPS = 8;
const RAYS_OUT = 0.35;

/// Each region kind's tone (as PALETTES): what the dark and the light parts
/// of the picture are multiplied by, and how colourful it is (1: as drawn).
/// Light on purpose: nothing moves by more than a tenth.
export const TONES = [
  { dark: [0.97, 1.0, 1.03], light: [1.03, 1.01, 0.97], rich: 1.05 }, // steppe: golden light, blue shade
  { dark: [1.02, 0.98, 0.97], light: [1.04, 1.0, 0.94], rich: 1.04 }, // desert: hot
  { dark: [0.94, 0.99, 1.06], light: [1.0, 1.0, 1.01], rich: 0.97 }, // snow: cold shade, clean white
  { dark: [0.96, 1.02, 0.99], light: [1.02, 1.02, 0.95], rich: 1.05 }, // forest: green shade, warm gaps
  { dark: [0.95, 0.99, 1.06], light: [1.01, 1.0, 1.02], rich: 1.06 }, // tech city: cool, its neon strong
  { dark: [1.02, 0.98, 0.96], light: [1.04, 1.01, 0.95], rich: 1.03 }, // old city: warm stone
  { dark: [0.99, 1.0, 1.01], light: [1.03, 1.02, 0.97], rich: 1.07 }, // village: fresh
];
const PLAIN = { dark: [1, 1, 1], light: [1, 1, 1], rich: 1 };

/// The tone between region kinds `a` and `b` (`u` of the way; Track.regionMix),
/// `much` of it (0-1).
export function toneOf({ a, b, u }, much = 1) {
  const blend = (name, k) => {
    const of = (tone) => (k === undefined ? tone[name] : tone[name][k]);
    const own = of(TONES[a]) + (of(TONES[b]) - of(TONES[a])) * u;
    return of(PLAIN) + (own - of(PLAIN)) * much;
  };
  return { dark: [0, 1, 2].map((k) => blend("dark", k)), light: [0, 1, 2].map((k) => blend("light", k)), rich: blend("rich") };
}

const ahead = new THREE.Vector3();
const spot = new THREE.Vector3();

/// Where the sun (direction `sun`) is in `camera`'s picture (0-1 each way, y
/// up; also outside of it) and how strong its rays are (0-1: fading out as
/// it leaves the picture, none when it is behind).
export function sunSpot(camera, sun) {
  camera.getWorldDirection(ahead);
  if (ahead.dot(sun) < 0.1) return { at: [0.5, 0.5], strength: 0 };
  spot.copy(camera.position).addScaledVector(sun, 1000).project(camera);
  const at = [(spot.x + 1) / 2, (spot.y + 1) / 2];
  const outside = Math.hypot(Math.max(0, -at[0], at[0] - 1) * camera.aspect, Math.max(0, -at[1], at[1] - 1));
  const t = Math.max(0, 1 - outside / RAYS_OUT);
  return { at, strength: t * t * (3 - 2 * t) };
}

const VERTEX = `
  varying vec2 vUv;
  void main() {
    vUv = uv;
    gl_Position = vec4(position.xy, 0.0, 1.0);
  }`;

/// How bright a pixel's glow is (0-1) for its colour (0-1 a channel): the
/// shader's `bright`, in plain JS for the tests.
export function glowOf([r, g, b]) {
  const top = Math.max(r, g, b);
  const low = Math.min(r, g, b);
  const t = Math.min(1, Math.max(0, (top - GLOW_FROM) / (1 - GLOW_FROM)));
  return t * t * (3 - 2 * t) * (1 + GLOW_COLOURFUL * (top - low));
}

export class Glow {
  constructor() {
    this.size = new THREE.Vector2();
    this.frame = null; // the copy of the finished picture
    // 8 bits a channel: the picture is already tone mapped, and every
    // device can draw into these.
    const target = () => new THREE.WebGLRenderTarget(1, 1, { depthBuffer: false });
    [this.halfA, this.halfB, this.quarterA, this.quarterB] = [target(), target(), target(), target()];
    [this.raysA, this.raysB] = [target(), target()]; // a quarter in size
    this.raysReady = false; // their shader is built with the first picture, not in mid-ride
    const pass = (fragmentShader, uniforms) => new THREE.ShaderMaterial({
      uniforms, vertexShader: VERTEX, fragmentShader, depthTest: false, depthWrite: false, blending: THREE.NoBlending,
    });
    const f = (v) => v.toFixed(3);
    // The bright part, four samples a pixel of the smaller picture.
    this.bright = pass(`
      uniform sampler2D image;
      uniform vec2 texel;
      varying vec2 vUv;
      vec3 bright(vec3 c) {
        float top = max(c.r, max(c.g, c.b));
        float low = min(c.r, min(c.g, c.b));
        return c * smoothstep(${f(GLOW_FROM)}, 1.0, top) * (1.0 + ${f(GLOW_COLOURFUL)} * (top - low));
      }
      void main() {
        vec3 sum = bright(texture2D(image, vUv + texel * vec2(-0.5, -0.5)).rgb)
          + bright(texture2D(image, vUv + texel * vec2(0.5, -0.5)).rgb)
          + bright(texture2D(image, vUv + texel * vec2(-0.5, 0.5)).rgb)
          + bright(texture2D(image, vUv + texel * vec2(0.5, 0.5)).rgb);
        gl_FragColor = vec4(sum * 0.25, 1.0);
      }`, { image: { value: null }, texel: { value: new THREE.Vector2() } });
    // A Gaussian blur one way (9 taps through 5 bilinear samples).
    this.blur = pass(`
      uniform sampler2D image;
      uniform vec2 step;
      varying vec2 vUv;
      void main() {
        vec3 c = texture2D(image, vUv).rgb * 0.2270;
        c += (texture2D(image, vUv + step * 1.3846).rgb + texture2D(image, vUv - step * 1.3846).rgb) * 0.3162;
        c += (texture2D(image, vUv + step * 3.2308).rgb + texture2D(image, vUv - step * 3.2308).rgb) * 0.0703;
        gl_FragColor = vec4(c, 1.0);
      }`, { image: { value: null }, step: { value: new THREE.Vector2() } });
    // A plain copy (half size to quarter size).
    this.copy = pass(`
      uniform sampler2D image;
      varying vec2 vUv;
      void main() { gl_FragColor = texture2D(image, vUv); }`, { image: { value: null } });
    // The mean of RAYS_TAPS samples over `reach` of the way to the sun; with
    // `near` only of what is bright close to it.
    this.rays = pass(`
      uniform sampler2D image;
      uniform vec2 sun;
      uniform float reach;
      uniform float aspect;
      uniform float near;
      varying vec2 vUv;
      void main() {
        vec2 way = (sun - vUv) * reach / ${f(RAYS_TAPS)};
        vec3 sum = vec3(0.0);
        for (int k = 0; k < ${RAYS_TAPS}; k++) {
          vec2 at = vUv + way * float(k);
          float close = 1.0 - smoothstep(0.1, ${f(RAYS_FROM)}, length((at - sun) * vec2(aspect, 1.0)));
          sum += texture2D(image, at).rgb * mix(1.0, close, near);
        }
        gl_FragColor = vec4(sum / ${f(RAYS_TAPS)}, 1.0);
      }`, { image: { value: null }, sun: { value: new THREE.Vector2() }, reach: { value: 0 }, aspect: { value: 1 }, near: { value: 0 } });
    // The picture back, with the glow, the rays, the region's tone and the vignette.
    this.finish = pass(`
      uniform sampler2D image;
      uniform sampler2D near;
      uniform sampler2D wide;
      uniform sampler2D rays;
      uniform float shining;
      uniform vec3 dark;
      uniform vec3 light;
      uniform float rich;
      varying vec2 vUv;
      void main() {
        vec3 c = texture2D(image, vUv).rgb;
        vec3 glow = texture2D(near, vUv).rgb * ${f(GLOW_NEAR)} + texture2D(wide, vUv).rgb * ${f(GLOW_WIDE)};
        if (shining > 0.0) glow += texture2D(rays, vUv).rgb * vec3(${RAYS_COLOR.map(f)}) * shining;
        // Screen the glow over the picture, so whites don't burn out.
        c = 1.0 - (1.0 - c) * (1.0 - min(glow, vec3(1.0)));
        float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
        c = max(mix(vec3(luma), c, rich), 0.0) * mix(dark, light, smoothstep(0.1, 0.9, luma));
        float corner = length(vUv - 0.5) * 1.4142;
        c *= 1.0 - ${f(VIGNETTE)} * smoothstep(0.5, 1.0, corner);
        gl_FragColor = vec4(c, 1.0);
      }`, { image: { value: null }, near: { value: null }, wide: { value: null }, rays: { value: null },
      shining: { value: 0 }, dark: { value: new THREE.Vector3() }, light: { value: new THREE.Vector3() }, rich: { value: 1 } });
    this.quad = new THREE.Mesh(new THREE.BufferGeometry(), this.bright);
    this.quad.geometry.setAttribute("position", new THREE.Float32BufferAttribute([-1, -1, 0, 3, -1, 0, -1, 3, 0], 3));
    this.quad.geometry.setAttribute("uv", new THREE.Float32BufferAttribute([0, 0, 2, 0, 0, 2], 2));
    this.quad.frustumCulled = false;
    this.scene = new THREE.Scene();
    this.scene.add(this.quad);
    this.camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
  }

  /// Sizes everything for the drawing buffer of `gl` (a WebGLRenderer).
  resize(gl) {
    gl.getDrawingBufferSize(this.size);
    const [w, h] = [Math.max(1, this.size.x), Math.max(1, this.size.y)];
    if (this.frame?.image.width !== w || this.frame?.image.height !== h) {
      this.frame?.dispose();
      this.frame = new THREE.FramebufferTexture(w, h);
      this.frame.minFilter = this.frame.magFilter = THREE.LinearFilter;
    }
    const half = [Math.max(1, Math.round(w / 2)), Math.max(1, Math.round(h / 2))];
    const quarter = [Math.max(1, Math.round(w / 4)), Math.max(1, Math.round(h / 4))];
    this.halfA.setSize(...half);
    this.halfB.setSize(...half);
    this.quarterA.setSize(...quarter);
    this.quarterB.setSize(...quarter);
    this.raysA.setSize(...quarter);
    this.raysB.setSize(...quarter);
  }

  /// Adds the glow to what `gl` has just drawn on the screen, with the sun's
  /// rays (`sun`: see sunSpot; null: none) and the region's tone (toneOf).
  apply(gl, sun = null, tone = PLAIN) {
    gl.getDrawingBufferSize(this.size);
    if (this.frame?.image.width !== this.size.x || this.frame?.image.height !== this.size.y) this.resize(gl);
    gl.copyFramebufferToTexture(this.frame);
    const [w, h] = [this.frame.image.width, this.frame.image.height];
    this.run(gl, this.bright, { image: this.frame, texel: [1 / w, 1 / h] }, this.halfA);
    this.blurBoth(gl, this.halfA, this.halfB);
    this.run(gl, this.copy, { image: this.halfA.texture }, this.quarterA);
    this.blurBoth(gl, this.quarterA, this.quarterB);
    const shining = (sun?.strength ?? 0) * RAYS;
    if (sun && (shining > 0 || !this.raysReady)) {
      this.raysReady = true;
      const passes = { sun: sun.at, aspect: w / h };
      this.run(gl, this.rays, { ...passes, image: this.quarterA.texture, reach: RAYS_REACH, near: 1 }, this.raysA);
      this.run(gl, this.rays, { ...passes, image: this.raysA.texture, reach: RAYS_REACH / RAYS_TAPS, near: 0 }, this.raysB);
    }
    this.run(gl, this.finish, {
      image: this.frame, near: this.halfA.texture, wide: this.quarterA.texture, rays: this.raysB.texture, shining, ...tone,
    }, null);
  }

  /// Blurs target `a` across then down (through `b`), back into `a`.
  blurBoth(gl, a, b) {
    this.run(gl, this.blur, { image: a.texture, step: [1 / a.width, 0] }, b);
    this.run(gl, this.blur, { image: b.texture, step: [0, 1 / a.height] }, a);
  }

  /// Draws one full-screen pass of `material` with `values` into `target`
  /// (null: the screen).
  run(gl, material, values, target) {
    for (const [name, v] of Object.entries(values)) {
      const u = material.uniforms[name];
      if (Array.isArray(v)) u.value.set(...v);
      else u.value = v;
    }
    this.quad.material = material;
    gl.setRenderTarget(target);
    gl.render(this.scene, this.camera);
  }

  dispose() {
    this.frame?.dispose();
    for (const t of [this.halfA, this.halfB, this.quarterA, this.quarterB, this.raysA, this.raysB]) t.dispose();
    for (const m of [this.bright, this.blur, this.copy, this.rays, this.finish]) m.dispose();
    this.quad.geometry.dispose();
  }
}
