// Everything far away, built once and carried along with the camera: a
// gradient sky dome with a sun, drifting clouds, two rings of mountains, and
// a wide plain below the valley so the horizon is never empty. The lights
// live here too, so the sun stays where the sky shows it.

import * as THREE from "../vendor/three/three.module.js";
import { hash01, mix } from "./track.js";

const SUN = new THREE.Vector3(-0.45, 0.62, -0.64).normalize(); // in the sky's own frame
const CLOUDS = 16;

export class Sky {
  constructor(scene) {
    this.group = new THREE.Group(); // follows the camera, turns with the loop
    scene.add(this.group);

    this.dome = new THREE.Mesh(new THREE.SphereGeometry(2000, 32, 16), new THREE.ShaderMaterial({
      uniforms: {
        top: { value: new THREE.Color() },
        horizon: { value: new THREE.Color() },
        sun: { value: SUN },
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
        varying vec3 vDir;
        void main() {
          vec3 d = normalize(vDir);
          vec3 c = mix(horizon, top, pow(max(d.y, 0.0), 0.5));
          float s = max(dot(d, sun), 0.0);
          c += vec3(1.0, 0.92, 0.75) * (pow(s, 600.0) * 3.0 + pow(s, 10.0) * 0.22);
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

    this.cloudMaterial = new THREE.SpriteMaterial({ map: cloudTexture(), transparent: true, depthWrite: false, fog: false });
    for (let k = 0; k < CLOUDS; k++) {
      const a = (k / CLOUDS) * Math.PI * 2 + hash01(k * 5) * 0.4;
      const d = 700 + hash01(k * 5 + 1) * 350;
      const cloud = new THREE.Sprite(this.cloudMaterial);
      cloud.position.set(Math.cos(a) * d, 170 + hash01(k * 5 + 2) * 170, Math.sin(a) * d);
      const w = 260 + hash01(k * 5 + 3) * 300;
      cloud.scale.set(w, w * 0.35, 1);
      cloud.renderOrder = -4;
      this.group.add(cloud);
    }

    // The wide plain far below the valley walls.
    this.plain = new THREE.Mesh(new THREE.CircleGeometry(3000, 48).rotateX(-Math.PI / 2),
      new THREE.MeshBasicMaterial({ color: 0x888888 }));
    this.plain.renderOrder = -6;
    scene.add(this.plain);

    this.hemi = new THREE.HemisphereLight(0xffffff, 0x666666, 2.0);
    this.sun = new THREE.DirectionalLight(0xfff2dd, 2.2);
    scene.add(this.hemi, this.sun);
    this.palette = null;
  }

  /// A ring of mountains `radius` m away, peaks `low`-`high` m tall.
  ridge(radius, low, high, salt) {
    const n = 180;
    const pos = [];
    const col = [];
    const index = [];
    for (let i = 0; i <= n; i++) {
      const a = (i / n) * Math.PI * 2;
      const u = a + salt;
      const r = 0.5 + 0.28 * Math.sin(u * 3 + salt) + 0.14 * Math.sin(u * 7 + 1.3 * salt) +
        0.08 * Math.sin(u * 17 + 0.4 * salt);
      const h = low + (high - low) * Math.max(0, Math.min(1, r));
      const x = Math.cos(a) * radius;
      const z = Math.sin(a) * radius;
      // Foot, shoulder and peak; lighter (and snowier) towards the top.
      for (const [y, c] of [[-80, 0.72], [h * 0.7, 0.86], [h, h > high * 0.8 ? 1 : 0.94]]) {
        pos.push(x, y, z);
        col.push(c, c, c);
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
    g.setIndex(index);
    const mesh = new THREE.Mesh(g, new THREE.MeshBasicMaterial({ vertexColors: true, fog: false, side: THREE.DoubleSide }));
    mesh.renderOrder = -5;
    mesh.frustumCulled = false;
    return { mesh };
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
    set(this.far.mesh.material.color, mix(p.ridgeFar, p.fog, 0.45));
    set(this.near.mesh.material.color, mix(p.ridgeNear, p.fog, 0.4));
    set(this.plain.material.color, mix(p.grassA, p.fog, 0.5));
    set(this.cloudMaterial.color, mix([255, 255, 255], p.skyHorizon, 0.25));
    set(fog.color, p.fog);
    set(this.hemi.color, mix(p.skyTop, [255, 255, 255], 0.55));
    set(this.hemi.groundColor, mix(p.grassA, [120, 110, 100], 0.4));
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
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
}
