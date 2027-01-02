// Less work a frame (M48 C): horses out of view aren't posed, far ones every
// other frame, and name tags are drawn once.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const dir = new URL("../../client/js/", import.meta.url);
const { Riders } = await import(new URL("riders.js", dir));
const { Overlay } = await import(new URL("overlay.js", dir));

/// The frames of 8 on which a horse at `d` m is posed, seen from frame `from` on.
function posed(d, { from = 0, broadcast = false, fallsAt = 99 } = {}) {
  const stage = { frameNo: 0, scene: null, camera: { position: 0 } };
  const riders = new Riders(stage);
  stage.inView = () => stage.frameNo >= from;
  const mesh = { userData: {}, position: { distanceTo: () => d } };
  const frames = [];
  for (; stage.frameNo < 8; stage.frameNo++) {
    const r = { id: 2, mounted: stage.frameNo < fallsAt };
    if (riders.toPose(mesh, r, { broadcast })) frames.push(stage.frameNo);
  }
  return frames;
}

test("a horse is posed when it can be seen, far off every other frame", () => {
  const all = [0, 1, 2, 3, 4, 5, 6, 7];
  assert.deepEqual(posed(10), all);
  assert.deepEqual(posed(100), [0, 2, 4, 6]);
  assert.deepEqual(posed(10, { from: 99 }), []);
  assert.deepEqual(posed(100, { from: 3 }), [3, 4, 6], "at once when it comes into view");
  assert.deepEqual(posed(100, { fallsAt: 5 }), [0, 2, 4, 5, 6], "at once when it falls");
  assert.deepEqual(posed(100, { broadcast: true }), all);
});

test("a name tag is drawn once for each name, colour and size", () => {
  let drawn = 0;
  const canvas = () => {
    const ctx = new Proxy({}, {
      get: (_, k) => (k === "measureText" ? () => ({ width: 40 }) : k === "drawImage" ? () => drawn++ : () => {}),
      set: () => true,
    });
    return { getContext: () => ctx, after() {} };
  };
  const made = [];
  const before = globalThis.document;
  globalThis.document = {
    createElement() {
      made.push(canvas());
      return made.at(-1);
    },
  };
  try {
    const overlay = new Overlay(canvas());
    overlay.resize(800, 400, 1);
    made.length = 0;
    for (let k = 0; k < 10; k++) overlay.nameTag(k, 50, 60, "Ana", "#f00", 0.5);
    assert.deepEqual([made.length, drawn], [1, 10]);
    assert.equal(made[0].width, (40 + 15) * 2, "twice as sharp as the screen");
    overlay.nameTag(0, 50, 60, "Ana", "#0f0", 1);
    overlay.nameTag(0, 50, 34, "Ana", "#f00", 1);
    assert.equal(made.length, 3);
    for (let k = 0; k < 300; k++) overlay.nameTag(0, 50, 60, `N${k}`, "#f00", 1);
    assert.ok(overlay.tags.size <= 100, "not kept for ever");
  } finally {
    globalThis.document = before;
  }
});
