// Glow (M26 F, High only): a soft bloom round what is brightest on screen
// (the sun and the sky round it, orbs, spells, rocket flames, neon, white
// cloud tops) and a light vignette. It works on the finished picture: the
// frame is copied, its brightest parts picked out at half size, blurred there
// and again at a quarter size, and added back over the copy, darkened a
// little toward the corners. The picture itself is drawn as on every other
// level, so High looks the same as Medium underneath the glow.

import * as THREE from "../vendor/three/three.module.js";

// The bright part: from GLOW_FROM of the brightest channel up to full, a
// little more for saturated colours (orbs, flames, neon) than for white.
export const GLOW_FROM = 0.9;
const GLOW_COLOURFUL = 0.35;
// How much of the half-size and quarter-size blur is added back.
const GLOW_NEAR = 0.45;
const GLOW_WIDE = 0.35;
// The corners are this much darker (none in the middle half of the screen).
const VIGNETTE = 0.18;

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
    // The picture back, with the glow and the vignette.
    this.finish = pass(`
      uniform sampler2D image;
      uniform sampler2D near;
      uniform sampler2D wide;
      varying vec2 vUv;
      void main() {
        vec3 c = texture2D(image, vUv).rgb;
        vec3 glow = texture2D(near, vUv).rgb * ${f(GLOW_NEAR)} + texture2D(wide, vUv).rgb * ${f(GLOW_WIDE)};
        // Screen the glow over the picture, so whites don't burn out.
        c = 1.0 - (1.0 - c) * (1.0 - min(glow, vec3(1.0)));
        float corner = length(vUv - 0.5) * 1.4142;
        c *= 1.0 - ${f(VIGNETTE)} * smoothstep(0.5, 1.0, corner);
        gl_FragColor = vec4(c, 1.0);
      }`, { image: { value: null }, near: { value: null }, wide: { value: null } });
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
  }

  /// Adds the glow to what `gl` has just drawn on the screen.
  apply(gl) {
    gl.getDrawingBufferSize(this.size);
    if (this.frame?.image.width !== this.size.x || this.frame?.image.height !== this.size.y) this.resize(gl);
    gl.copyFramebufferToTexture(this.frame);
    const [w, h] = [this.frame.image.width, this.frame.image.height];
    this.run(gl, this.bright, { image: this.frame, texel: [1 / w, 1 / h] }, this.halfA);
    this.blurBoth(gl, this.halfA, this.halfB);
    this.run(gl, this.copy, { image: this.halfA.texture }, this.quarterA);
    this.blurBoth(gl, this.quarterA, this.quarterB);
    this.run(gl, this.finish, { image: this.frame, near: this.halfA.texture, wide: this.quarterA.texture }, null);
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
    for (const t of [this.halfA, this.halfB, this.quarterA, this.quarterB]) t.dispose();
    for (const m of [this.bright, this.blur, this.copy, this.finish]) m.dispose();
    this.quad.geometry.dispose();
  }
}
