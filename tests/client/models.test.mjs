import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const { Parts, createCow, createHorse, createPerson, detailAt, lookFor, paint, posedOnFrame, setDetail } = await import(new URL("../../client/js/models.js", import.meta.url));

test("horses share one shape and differ in colours only", () => {
  const a = createHorse(lookFor(1)).geometry;
  const b = createHorse(lookFor(2)).geometry;
  for (const name of ["position", "normal", "skinIndex", "skinWeight"]) {
    assert.equal(a.attributes[name], b.attributes[name], name);
  }
  assert.equal(a.index, b.index);
  assert.notDeepEqual(a.attributes.color.array, b.attributes.color.array);
  assert.ok(b.attributes.color.array.every(Number.isFinite));
});

test("a shape is painted bottom to top, by colour name or directly", () => {
  const p = new Parts();
  p.box([0, 0, 0], [1, 1, 1], 0, "coat");
  p.ellipsoid([0, 0, 0], [1, 1, 1], 0, "#000000", "coat");
  const { position, color } = paint(p.shape(), { coat: "#ffffff" }).attributes;
  assert.equal(color.getX(0), 1); // the box: coat all over
  let low = 24; // the ball's vertices start after the box's
  let high = 24;
  for (let i = 24; i < position.count; i++) {
    if (position.getY(i) < position.getY(low)) low = i;
    if (position.getY(i) > position.getY(high)) high = i;
  }
  assert.ok(Math.abs(color.getX(low)) < 1e-6 && Math.abs(color.getX(high) - 1) < 1e-6);
});

test("horses and riders get simpler with distance, on the same bones", () => {
  for (const mesh of [createHorse(lookFor(1)), createPerson(lookFor(1))]) {
    const triangles = (d) => {
      setDetail(mesh, d);
      return Math.min(mesh.geometry.drawRange.count, mesh.geometry.index.count) / 3;
    };
    const [near, middle, far] = [10, 40, 100].map(triangles);
    assert.ok(middle < near * 0.5 && far < near * 0.3, `${near} ${middle} ${far}`);
    const { skinIndex, color } = mesh.geometry.attributes;
    assert.ok(skinIndex.array.every((b) => b < mesh.skeleton.bones.length));
    assert.ok(color.array.every(Number.isFinite));
    assert.equal(triangles(10), near);
  }
});

test("detail doesn't flicker at the border", () => {
  assert.equal(detailAt(21, 0), 0);
  assert.equal(detailAt(22.5, 0), 1);
  assert.equal(detailAt(21, 1), 1); // only back once clearly nearer
  assert.equal(detailAt(19, 1), 0);
  assert.equal(detailAt(54, 2), 2);
  assert.equal(detailAt(40, 2), 1);
  assert.equal(detailAt(-10, 0), 2); // behind the camera
  assert.equal(detailAt(-2, 2), 0);
});

test("cattle near the camera are posed every frame, far ones every other, half the herd at a time", () => {
  for (let frame = 0; frame < 4; frame++) {
    for (let k = 0; k < 6; k++) {
      assert.equal(posedOnFrame(k, 40, frame), true);
      assert.equal(posedOnFrame(k, -30, frame), true);
    }
  }
  const posed = (frame) => [0, 1, 2, 3, 4, 5].filter((k) => posedOnFrame(k, 120, frame));
  assert.deepEqual(posed(0), [0, 2, 4]);
  assert.deepEqual(posed(1), [1, 3, 5]);
  assert.deepEqual(posed(2), [0, 2, 4]);
  // Every far head still moves on every second frame.
  for (let k = 0; k < 6; k++) assert.equal(posedOnFrame(k, 41, 7) !== posedOnFrame(k, 41, 8), true);
});

test("up close a horse, a rider and a cow cast their simplest shape's shadow and are drawn in full again after", () => {
  for (const mesh of [createHorse(lookFor(1)), createPerson(lookFor(1)), createCow(1)]) {
    setDetail(mesh, 100);
    const simplest = mesh.geometry;
    for (const d of [10, 40]) {
      setDetail(mesh, d);
      const geo = mesh.geometry;
      const full = { ...geo.drawRange };
      mesh.onBeforeShadow(null, mesh, null, null, geo);
      assert.equal(geo.drawRange.count, simplest.index.count);
      assert.equal(geo.drawRange.start + geo.drawRange.count, geo.index.count);
      // The same faces: every corner where the simplest shape has it, on the same bone.
      for (let i = 0; i < simplest.index.count; i += 7) {
        const [a, b] = [geo.index.getX(geo.drawRange.start + i), simplest.index.getX(i)];
        for (const name of ["position", "skinIndex", "skinWeight", "color"]) {
          assert.equal(geo.attributes[name].getX(a), simplest.attributes[name].getX(b), name);
        }
      }
      mesh.onAfterShadow(null, mesh, null, null, geo);
      assert.deepEqual({ ...geo.drawRange }, full);
      assert.equal(full.start, 0);
    }
    // The simplest one casts itself.
    mesh.onBeforeShadow(null, mesh, null, null, simplest);
    assert.equal(simplest.drawRange.start, 0);
  }
});
