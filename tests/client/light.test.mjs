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
