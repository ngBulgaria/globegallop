// Lighter horses and scenery (M39 B): scenery's simpler shapes for far off
// (scenery.js, chunks.js), fewer faces on small round parts and one bone a
// point (models.js).
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { materials, worldOf } from "./road.mjs";

const dir = new URL("../../client/", import.meta.url);
const THREE = await import(new URL("vendor/three/three.module.js", dir));
const { Track } = await import(new URL("js/track.js", dir));
const { Chunks } = await import(new URL("js/chunks.js", dir));
const { MeshBuilder, OBJECTS, REGION_SCENERY } = await import(new URL("js/scenery.js", dir));
const { compact, freeOnceSent, toGeometry } = await import(new URL("js/geodata.js", dir));
const { simplerFrom } = await import(new URL("js/graphics.js", dir));
const { Parts, createCow, createHorse, createPerson, lookFor, setDetail } = await import(new URL("js/models.js", dir));

/// The box round what is drawn of `data` in [first vertex, how many].
function reach(data, [from, count]) {
  const pos = data.attrs.position.array;
  const lo = [Infinity, Infinity, Infinity];
  const hi = [-Infinity, -Infinity, -Infinity];
  for (let k = from * 3; k < (from + count) * 3; k++) {
    lo[k % 3] = Math.min(lo[k % 3], pos[k]);
    hi[k % 3] = Math.max(hi[k % 3], pos[k]);
  }
  return [...lo, ...hi];
}

test("every object far off is as big as close up, with no more triangles", () => {
  for (const [kind, region] of REGION_SCENERY.entries()) {
    const track = new Track(worldOf(kind));
    track.focus(0);
    const pal = track.paletteAt(1500).lin;
    const sizes = new Map(region.kinds.map(([name, , size]) => [name, size]));
    for (const [name, , , min, max] of region.rows ?? []) sizes.set(name, (min + max) / 2);
    sizes.set("post", 1.1);
    for (const [name, size] of sizes) {
      for (const h of [8, 12345]) {
        const b = new MeshBuilder();
        OBJECTS[name](b, 0, 0, 0, size, 0.4, pal, h, 5);
        const data = b.arrays();
        assert.ok(data.far[1] > 0 && data.far[1] <= data.near[1], `${name}: ${data.near[1]} and ${data.far[1]}`);
        // Within a third of a metre, or a tenth of it for something bigger.
        const [near, far] = [reach(data, data.near), reach(data, data.far)];
        const slack = Math.max(0.34, size * 0.1);
        near.forEach((v, k) => assert.ok(Math.abs(v - far[k]) <= slack, `${name} side ${k}: ${v} and ${far[k]}`));
      }
    }
  }
});

test("what stands on the ground is drawn before it, unless asked otherwise", () => {
  const world = worldOf(5);
  const orders = (first) => {
    const track = new Track(world);
    track.focus(0);
    const chunks = new Chunks(track, world, materials(), new THREE.Group());
    chunks.standingFirst = first;
    chunks.update(50, 0, 10, { x: 0, z: 0 });
    const of = (name) => [...chunks.chunks.values()][0].group.children
      .find((m) => m.geometry === [...chunks.chunks.values()][0].geos[name]).renderOrder;
    return [of("scenery"), of("terrain"), of("road")];
  };
  assert.deepEqual(orders(true), [-1, 0, 0]);
  assert.deepEqual(orders(false), [0, 0, 0]);
});

test("packed scenery looks the same and is let go of once sent", () => {
  const track = new Track(worldOf(5));
  track.focus(0);
  const b = new MeshBuilder();
  for (const h of [1, 7919, 40000]) OBJECTS.townhouse(b, h % 50, 0, 0, 8, h % 3, track.paletteAt(1500).lin, h, 5);
  OBJECTS.tree(b, 30, 0, 0, 5, 0, track.paletteAt(1500).lin, 1, 5);
  const plain = b.arrays();
  const [before, after] = [toGeometry(plain), toGeometry(compact(plain))];
  const half = THREE.DataUtils.fromHalfFloat;
  for (const [name, read, slack] of [["normal", (v) => v, 0.006], ["color", half, 0.001], ["sway", half, 0.002]]) {
    const [x, y] = [before.attributes[name], after.attributes[name]];
    assert.equal(x.count, y.count);
    for (let k = 0; k < x.count; k++) {
      for (let a = 0; a < x.itemSize; a++) {
        const [was, is] = [x.getComponent(k, a), read(y.getComponent(k, a))];
        assert.ok(Math.abs(was - is) <= slack * Math.max(1, Math.abs(was)), `${name}: ${was} and ${is}`);
      }
    }
  }
  const bytes = (g) => [...new Set(Object.values(g.attributes).map((a) => a.array ?? a.data.array))]
    .reduce((n, a) => n + a.byteLength, 0);
  const points = before.attributes.position.count;
  assert.deepEqual([bytes(before) / points, bytes(after) / points], [40, 24]);
  freeOnceSent(after);
  for (const a of Object.values(after.attributes)) (a.data ?? a).onUploadCallback();
  assert.equal(after.attributes.position.array, null);
  assert.equal(after.attributes.color.data.array, null);
  assert.equal(after.attributes.position.count, points);
});

test("both shapes lie in one buffer, what they share once", () => {
  const tri = (n) => ({ tris: [n, 0, 0, n, 1, 0, n, 0, 1], y0: 0, y1: 1 });
  const at = { x: 0, y: 0, z: 0 };
  const b = new MeshBuilder();
  b.add(tri(1), at, [1, 0, 0]);
  b.twoShapes((far) => b.add(tri(far ? 3 : 2), at, far ? [0, 0, 1] : [0, 1, 0]));
  b.bend(1, 0, 1);
  b.add(tri(4), at, [1, 1, 1]);
  b.twoShapes((far) => far || b.add(tri(5), at, [0, 1, 0]));
  const { attrs, near, far } = b.arrays();
  const which = ([from, count]) => Array.from({ length: count / 3 }, (_, k) => attrs.position.array[(from + k * 3) * 3]);
  assert.deepEqual(which(near), [2, 5, 1, 4]);
  assert.deepEqual(which(far), [1, 4, 3]);
  assert.equal(attrs.position.array.length, 5 * 9);
  // Colours and sway go with their triangles.
  assert.deepEqual([...attrs.color.array.slice(0, 3)], [0, 1, 0]);
  assert.deepEqual([...attrs.color.array.slice(-3)], [0, 0, 1]);
  assert.deepEqual([...attrs.sway.array.slice(9, 12)], [0, 1, 0]); // the triangle added last to both
  const geo = b.geometry();
  assert.deepEqual([geo.drawRange.start, geo.drawRange.count], near);
});

test("chunks far off draw the simpler shapes, and turn back close by without flickering", () => {
  const world = worldOf(3);
  const track = new Track(world);
  track.focus(0);
  const chunks = new Chunks(track, world, materials(), new THREE.Group());
  chunks.simplerFrom = 300;
  while (chunks.update(50, 40, 1000, { x: 0, z: 0 }) !== Infinity);
  const drawn = (c) => {
    const { drawRange, userData } = chunks.chunks.get(c).geos.scenery;
    const range = [drawRange.start, drawRange.count];
    if (String(range) === String(userData.near)) return "near";
    return String(range) === String(userData.far) ? "far" : "neither";
  };
  assert.deepEqual([0, 1, 2, 3, 4, 7, 10].map(drawn), ["near", "near", "near", "near", "far", "far", "far"]);
  chunks.update(95, 40, 1000, { x: 0, z: 0 }); // chunk 4 starts 305 m ahead
  assert.equal(drawn(4), "far");
  chunks.update(105, 40, 1000, { x: 0, z: 0 });
  assert.equal(drawn(4), "near");
  chunks.update(90, 40, 1000, { x: 0, z: 0 }); // 310 m: not yet simple again
  assert.equal(drawn(4), "near");
  chunks.update(75, 40, 1000, { x: 0, z: 0 });
  assert.equal(drawn(4), "far");
  const { near, far } = chunks.chunks.get(4).geos.scenery.userData;
  assert.ok(far[1] < near[1] * 0.8, `${far[1]} of ${near[1]}`);
});

test("scenery turns simpler where a metre is only a few pixels", () => {
  const half = (fov) => Math.tan((fov * Math.PI) / 360);
  assert.ok(Math.abs(simplerFrom(1080, half(52)) - 300) < 5);
  assert.ok(simplerFrom(600, half(52)) < simplerFrom(1080, half(52))); // a phone: nearer
  assert.ok(simplerFrom(1080, half(36)) > simplerFrom(1080, half(52))); // zoomed in: farther
  assert.equal(simplerFrom(100, half(70)), 150);
  assert.equal(simplerFrom(4000, half(36)), 450);
});

test("the smaller a round part, the fewer faces it has", () => {
  const faces = (r) => {
    const p = new Parts();
    p.ellipsoid([0, 0, 0], [r, r / 2, r / 2], 0, "#ffffff");
    return p.shape().geo.index.count / 3;
  };
  const counts = [0.03, 0.07, 0.13, 0.4].map(faces);
  assert.deepEqual(counts, counts.toSorted((a, b) => a - b));
  assert.ok(counts[0] < 50 && counts[3] === 252, `${counts}`);
  const horse = createHorse(lookFor(1));
  setDetail(horse, 10);
  assert.ok(horse.geometry.drawRange.count / 3 < 8000, `${horse.geometry.drawRange.count / 3} triangles close up`);
});

test("every point follows one bone, or two where a joint bends up close; the shaders read no more", () => {
  const twoBones = (mesh, d) => {
    setDetail(mesh, d);
    const { drawRange, index, attributes } = mesh.geometry;
    const { skinIndex, skinWeight } = attributes;
    let n = 0;
    for (let i = 0; i < skinWeight.count; i++) {
      assert.ok(Math.abs(skinWeight.getX(i) + skinWeight.getY(i) - 1) < 1e-6 && skinWeight.getZ(i) === 0);
      if (skinWeight.getY(i) > 0) assert.notEqual(skinIndex.getX(i), skinIndex.getY(i));
    }
    for (let k = 0; k < drawRange.count; k++) if (skinWeight.getY(index.getX(k)) > 0) n++;
    return n;
  };
  const horse = createHorse(lookFor(1));
  assert.ok(twoBones(horse, 10) > 0, "knees, hocks and the neck");
  assert.equal(twoBones(horse, 40), 0);
  assert.equal(twoBones(createPerson(lookFor(1)), 10), 0);
  assert.equal(twoBones(createCow(0), 10), 0);
  const { skinbase_vertex, skinnormal_vertex, skinning_vertex } = THREE.ShaderChunk;
  assert.equal(skinbase_vertex.match(/getBoneMatrix/g).length, 2);
  assert.match(skinbase_vertex, /if \( skinWeight\.y > 0\.0 \)/); // the second one only where there is one
  for (const chunk of [skinnormal_vertex, skinning_vertex]) assert.ok(chunk.includes("boneMatX") && !/boneMat[YZW]|skinWeight/.test(chunk));
});
