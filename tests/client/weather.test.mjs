// Rain, lights and water (M39 C): client/js/weather.js, and what reads it in
// sky.js, nature.js and scenery.js.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { FOG_NEAR, Weather, greyed, moodOf, weather } = await import(new URL("js/weather.js", dir));
const { LIGHTS, PALETTES, SUN_UP, mix, toLinear } = await import(new URL("js/track.js", dir));
const { Sky } = await import(new URL("js/sky.js", dir));
const { swaying, waterMaterial, wetted } = await import(new URL("js/nature.js", dir));
const { MeshBuilder, OBJECTS } = await import(new URL("js/scenery.js", dir));
const { shadeFoot } = await import(new URL("js/chunks.js", dir));
const { LOOKS, shadersDiffer } = await import(new URL("js/graphics.js", dir));

test("in fair weather everything is as the region has it", () => {
  const { clear, clouds, fogNear, ...rest } = moodOf(0);
  assert.deepEqual([clear, clouds, fogNear], [1, 1, FOG_NEAR]);
  for (const [name, v] of Object.entries(rest)) assert.equal(v, 1, name);
  const c = [10, 120, 240];
  assert.equal(greyed(c, 0), c);
});

test("rain dims the land in every region, but not so far that the road is hard to see", () => {
  // The light on flat ground, as Sky.update sets it: the sun's and the sky's.
  const light = (kind, rain) => {
    const { sun, sunStrength, sky } = LIGHTS[kind];
    const mood = moodOf(rain);
    const from = (c, strength) => c.map(toLinear).map((v) => v * strength);
    const a = from(greyed(sun, rain), sunStrength * mood.sun * SUN_UP);
    const b = from(mix(greyed(PALETTES[kind].skyTop, rain), [255, 255, 255], 0.4), sky * mood.sky);
    return [0.2126, 0.7152, 0.0722].reduce((sum, w, i) => sum + w * (a[i] + b[i]), 0);
  };
  for (const kind of PALETTES.keys()) {
    const share = light(kind, 1) / light(kind, 0);
    assert.ok(share > 0.5 && share < 0.75, `kind ${kind}: ${share}`);
  }
});

test("rain sets in and passes smoothly, the road dries later, a jump elsewhere is there at once", () => {
  const w = new Weather();
  assert.equal(w.step(0, 1 / 60).sun, 1);
  let last = 0;
  for (let k = 0; k < 60; k++) {
    w.step(1, 1 / 60);
    assert.ok(w.rain > last && w.rain - last < 0.05);
    last = w.rain;
  }
  for (let k = 0; k < 600; k++) w.step(1, 1 / 60);
  assert.deepEqual([w.rain, w.wet, weather.wet.value], [1, 1, 1]);
  assert.ok(weather.lights.value > 1.5 && weather.clear.value < 0.1 && weather.clouds.value === 0);
  for (let k = 0; k < 180; k++) w.step(0, 1 / 60);
  assert.ok(w.rain < 0.01 && w.wet > 0.5, `${w.rain} ${w.wet}`);
  for (let k = 0; k < 3600; k++) w.step(0, 1 / 60);
  assert.deepEqual([w.rain, w.wet], [0, 0]);
  w.step(1, 0, true);
  assert.deepEqual([w.rain, w.wet], [1, 1]);
  w.step(0, 0, true);
  assert.equal(weather.lights.value, 1);
});

/// What `material` makes of three.js's own shader `name`.
function compiled(material, name) {
  const { vertexShader, fragmentShader } = THREE.ShaderLib[name];
  const shader = { uniforms: {}, vertexShader, fragmentShader };
  material.onBeforeCompile(shader);
  return shader;
}

test("the wet road and the rivers mirror the sky, lamps shine: all from values, no shader of its own for rain", () => {
  const road = compiled(wetted(new THREE.MeshLambertMaterial()), "lambert");
  const water = compiled(waterMaterial(), "lambert");
  for (const { fragmentShader, uniforms } of [road, water]) {
    assert.ok(fragmentShader.includes("vec3 skyMirror("));
    assert.match(fragmentShader, /outgoingLight = mix\( outgoingLight, skyMirror\([^;]*;\s*(\}\s*)?#endif\s*#include <opaque_fragment>/);
    assert.equal(uniforms.roadWet, weather.wet);
    assert.equal(uniforms.skyTop, weather.skyTop);
  }
  assert.match(road.fragmentShader, /diffuseColor\.rgb \*= 1\.0 - roadWet/);
  const scenery = compiled(swaying(new THREE.MeshLambertMaterial()), "lambert");
  assert.ok(scenery.vertexShader.includes("vShine = max( - sway, 0.0 )"));
  assert.ok(scenery.fragmentShader.includes("totalEmissiveRadiance += diffuseColor.rgb * vShine * lights"));
  assert.equal(scenery.uniforms.lights, weather.lights);
});

test("the mountains' snow takes three.js's colour as it is: four numbers, not three", () => {
  const { ridge, rowHeight, peakAt } = Sky.prototype;
  const { material } = ridge.call({ rowHeight, peakAt }, 1050, 50, 170, 11, 150).mesh;
  const { fragmentShader } = compiled(material, "basic");
  assert.match(THREE.ShaderChunk.color_pars_fragment, /varying vec4 vColor/);
  assert.match(fragmentShader, /vec3 faceLight = vColor\.rgb;/); // WebGL refuses vec3 = vec4: no mountains at all
});

test("lamps and neon shine near and far, about one window in five too; nothing else does", () => {
  const pal = Object.fromEntries(Object.entries(PALETTES[5]).map(([name, c]) => [name, c.map(toLinear)]));
  const build = (kind, h, size = 12) => {
    const b = new MeshBuilder();
    OBJECTS[kind](b, 0, 0, 0, size, 0, pal, h, 5);
    shadeFoot(b, 0, 0);
    return b.arrays();
  };
  const shining = (data, [from, count]) => {
    let n = 0;
    for (let k = from; k < from + count; k++) if (data.attrs.sway.array[k] < 0) n++;
    return n;
  };
  for (const kind of ["lamp", "lantern", "pylon"]) {
    const data = build(kind, 1);
    assert.ok(shining(data, data.near) > 0 && shining(data, data.far) > 0, kind);
  }
  for (const kind of ["tree", "rock", "wall", "fence", "barn"]) {
    const data = build(kind, 1, 5);
    assert.equal(shining(data, data.near) + shining(data, data.far), 0, kind);
  }
  let lit = 0;
  for (let h = 0; h < 300; h++) {
    const data = build("townhouse", h * 7919);
    const { sway, color } = data.attrs;
    assert.equal(shining(data, data.near) > 0, shining(data, data.far) > 0, `house ${h}`);
    for (let k = 0; k < sway.array.length; k++) {
      if (sway.array[k] >= 0) continue;
      assert.ok(color.array[k * 3] > color.array[k * 3 + 2], `house ${h}: warm light`);
    }
    lit += shining(data, data.near) / 18; // a pane: three faces
  }
  assert.ok(lit / 300 > 1 && lit / 300 < 3.5, `${lit / 300} lit windows a house`);
});

test("what shines isn't darkened toward the ground", () => {
  const b = new MeshBuilder();
  OBJECTS.lantern(b, 0, 0, 0, 1, 0, { lamp: [1, 0.8, 0.4] }, 1);
  shadeFoot(b, 0, 0);
  const { sway, color } = b.arrays().attrs;
  let seen = 0;
  for (let k = 0; k < sway.array.length; k++) {
    if (sway.array[k] >= 0) continue;
    seen++;
    assert.ok(Math.abs(color.array[k * 3] - 1) < 1e-6);
  }
  assert.ok(seen > 0);
});

test("Low mirrors nothing, and needs other shaders for it", () => {
  assert.deepEqual(LOOKS.map((l) => l.mirror), [false, true, true]);
  assert.ok(shadersDiffer(LOOKS[1], { ...LOOKS[1], mirror: false }));
  assert.ok(!shadersDiffer(LOOKS[1], LOOKS[2]));
});
