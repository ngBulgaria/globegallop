// Region lights and the air (M24 A): client/js/track.js LIGHTS, sky.js installAir.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { LIGHTS, PALETTES, FLAT_LIGHT, SUN_UP, mixLight } = await import(new URL("js/track.js", dir));
const { installAir } = await import(new URL("js/sky.js", dir));

test("every region kind has a light", () => {
  assert.equal(LIGHTS.length, PALETTES.length);
});

test("flat ground gets the same light in every region, so the palettes keep their colours", () => {
  for (const [kind, l] of LIGHTS.entries()) {
    const flat = l.sunStrength * SUN_UP + l.sky;
    assert.ok(Math.abs(flat - FLAT_LIGHT) / FLAT_LIGHT < 0.01, `kind ${kind}: ${flat}`);
  }
});

test("the light of a region is between its neighbours' at a border", () => {
  const [a, b] = [LIGHTS[1], LIGHTS[2]];
  assert.equal(mixLight(a, b, 0), a);
  assert.equal(mixLight(a, b, 1), b);
  const half = mixLight(a, b, 0.5);
  assert.equal(half.sunStrength, (a.sunStrength + b.sunStrength) / 2);
  assert.equal(half.sky, (a.sky + b.sky) / 2);
  assert.equal(half.snowCaps, (a.snowCaps + b.snowCaps) / 2);
  assert.deepEqual(half.sun, a.sun.map((c, i) => (c + b.sun[i]) / 2));
});

test("our fog replaces three.js's everywhere it is used", () => {
  installAir();
  for (const [name, chunk] of Object.entries(THREE.ShaderChunk)) {
    assert.ok(!chunk.includes("vFogDepth"), `${name} still uses three.js's fog`);
  }
  for (const name of ["fog_pars_vertex", "fog_vertex", "fog_pars_fragment", "fog_fragment"]) {
    assert.ok(THREE.ShaderChunk[name].includes("vFogRel"), name);
  }
});

// Golden light and a real sky (M26 C).
const { CLOUD_FROM, CLOUD_TO, SUN, SHADOW_REACH, cloudNoise, clouded, setDefine } = await import(
  new URL("js/sky.js", dir)
);

test("the golden sun is about 25° up, and the lights know how high it is", () => {
  assert.ok(Math.abs(Math.asin(SUN.y) * (180 / Math.PI) - 25) < 0.01);
  assert.ok(Math.abs(SUN.length() - 1) < 1e-9);
  assert.ok(Math.abs(SUN_UP - SUN.y) < 1e-9);
  assert.ok(SHADOW_REACH > 2 && SHADOW_REACH < 2.2);
});

test("cloud cover tiles without a seam and shades a fair part of the land", () => {
  const size = 128;
  const n = cloudNoise(size);
  let worstEdge = 0;
  let worstStep = 0;
  for (let i = 0; i < size; i++) {
    worstEdge = Math.max(worstEdge, Math.abs(n[i * size] - n[i * size + size - 1]), Math.abs(n[i] - n[(size - 1) * size + i]));
    for (let j = 1; j < size; j++) worstStep = Math.max(worstStep, Math.abs(n[i * size + j] - n[i * size + j - 1]));
  }
  assert.ok(worstEdge <= worstStep + 1, `edge ${worstEdge}, inside ${worstStep}`);
  const shaded = n.filter((v) => v / 255 > (CLOUD_FROM + CLOUD_TO) / 2).length / n.length;
  assert.ok(shaded > 0.15 && shaded < 0.5, `${shaded}`);
  assert.deepEqual(cloudNoise(size), n);
});

test("clouds' shadows patch the lit shader, keep the material's own changes, and switch by define", () => {
  const material = new THREE.MeshLambertMaterial();
  material.onBeforeCompile = (shader) => {
    shader.fragmentShader = shader.fragmentShader.replace("#include <common>", "#include <common>\n// mine");
  };
  const plainKey = new THREE.MeshLambertMaterial().customProgramCacheKey();
  clouded(material);
  assert.notEqual(material.customProgramCacheKey(), plainKey);
  const shader = {
    uniforms: {},
    vertexShader: THREE.ShaderLib.lambert.vertexShader,
    fragmentShader: THREE.ShaderLib.lambert.fragmentShader,
  };
  material.onBeforeCompile(shader);
  assert.ok(shader.fragmentShader.includes("// mine"));
  assert.ok(shader.vertexShader.includes("vCloudAt = cameraPosition.xz"));
  assert.ok(shader.fragmentShader.includes("reflectedLight.directDiffuse *="));
  assert.ok(shader.uniforms.cloudMap && shader.uniforms.cloudShift);
  setDefine([material], "USE_CLOUDS", true);
  assert.equal(material.defines.USE_CLOUDS, "");
  const version = material.version;
  setDefine([material], "USE_CLOUDS", true);
  assert.equal(material.version, version);
  setDefine([material], "USE_CLOUDS", false);
  assert.equal(material.defines.USE_CLOUDS, undefined);
});
