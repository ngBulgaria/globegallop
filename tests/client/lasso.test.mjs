// The lasso as it is drawn: client/js/lasso.js.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const js = (name) => import(new URL(`../../client/${name}`, import.meta.url));
const THREE = await js("vendor/three/three.module.js");
const { Lassos, PULL_BACK, ROPE_HALF, ROPE_POINTS } = await js("js/lasso.js");

const LASSO = 3;
const TICK = 0.05;
const close = (a, b, msg, by = 1e-3) => assert.ok(Math.abs(a - b) < by, `${msg}: ${a}, not ${b}`);

/// A straight road along -z with the camera at its start, and a rider (id 7)
/// at 10 m who throws.
function scene() {
  const lassos = new Lassos(new THREE.Scene());
  const world = {
    shadows: 0,
    at: (s, x, up) => ({ x, y: up, z: -s, th: 0 }),
    placeObject(obj, s, x, up) {
      const p = this.at(s, x, up);
      obj.position.set(p.x, p.y, p.z);
      return p;
    },
    blob() { this.shadows++; },
    riders: { leanOf: () => 0 },
  };
  const rider = { id: 7, s: 10, x: 1, height: 0, mounted: true };
  const flying = (s) => [{ id: 1, kind: LASSO, s, x: 2, owner: 7 }, { id: 2, kind: 0, s: 5, x: 0, owner: 7 }];
  const draw = (entities, dt, riders = [rider]) => lassos.draw(entities, riders, dt, world);
  const loop = () => -lassos.all.get(1).loop.position.z; // where it is on the road
  /// The middle of the rope at point k.
  const rope = (k) => {
    const at = lassos.all.get(1).rope.geometry.attributes.position;
    const mean = (get) => (get.call(at, k * 4) + get.call(at, k * 4 + 1)) / 2;
    return { x: mean(at.getX), y: mean(at.getY), s: -mean(at.getZ), half: (at.getX(k * 4 + 1) - at.getX(k * 4)) / 2 };
  };
  return { lassos, world, rider, flying, draw, loop, rope };
}

test("it flies as fast as in the game", () => {
  const speed = (file, name) => Number(new RegExp(`${name}(?:: f32)? = ([\\d.]+)`)
    .exec(readFileSync(new URL(`../../${file}`, import.meta.url), "utf8"))[1]);
  assert.equal(speed("client/js/lasso.js", "LASSO_SPEED"), speed("shared/src/tuning.rs", "LASSO_SPEED"));
});

test("the rope runs from the thrower's hand to the loop, and shows from far off", () => {
  const { lassos, world, flying, draw, rope } = scene();
  draw(flying(140), 0);
  assert.equal(lassos.all.size, 1, "the vine is not one");
  assert.equal(world.shadows, 1);
  const [hand, middle, end] = [rope(0), rope(ROPE_POINTS / 2), rope(ROPE_POINTS - 1)];
  close(hand.s, 10, "from the rider");
  close(hand.x, 1.35, "from their hand");
  close(hand.y, 2.2, "in the saddle");
  close(end.s, 140, "to the loop");
  close(end.x, 2, "to the loop");
  assert.ok(middle.y < 1.3 && middle.y > 0.8, `sags, off the ground: ${middle.y}`);
  close(hand.half, ROPE_HALF, "a rope's width up close");
  assert.ok(end.half > 4 * ROPE_HALF, "thicker far off");
  assert.ok(Math.max(...lassos.all.get(1).rope.geometry.index.array) < ROPE_POINTS * 4);
});

test("between ticks it moves on; paused it stands still; at 4x it keeps up", () => {
  const { flying, draw, loop } = scene();
  draw(flying(50), 0);
  draw(flying(50), 0.02);
  close(loop(), 50 + 0.02 * 90, "moved on");
  const was = loop();
  for (let k = 0; k < 100; k++) draw(flying(50), 0);
  close(loop(), was, "paused");
  // 4x: a frame of 1/60 s is 4/60 s of the game, a tick and a third.
  let told = 50;
  let game = 0;
  for (let k = 1; k < 20; k++) {
    game += 4 / 60;
    told = 50 + Math.floor(game / TICK + 1e-9) * TICK * 90;
    draw(flying(told), 4 / 60);
    assert.ok(loop() >= told && loop() <= told + 0.061 * 90, `${loop()} for ${told}`);
  }
});

test("where it ends it is pulled back to the hand, then gone", () => {
  const { lassos, rider, flying, draw, loop } = scene();
  draw(flying(100), 0);
  draw([], 0);
  close(loop(), 100, "just ended");
  draw([], PULL_BACK / 2);
  close(loop(), 55, "half way back");
  draw([], 0);
  assert.equal(lassos.all.size, 1, "paused: still there");
  rider.mounted = false;
  draw([], PULL_BACK * 0.49);
  assert.ok(Math.abs(loop() - 10) < 2);
  draw([], PULL_BACK * 0.02);
  assert.equal(lassos.all.size, 0);
  assert.equal(lassos.scene.children.length, 0, "nothing left in the scene");
});

test("a thrower out of view, a jump to another moment, and one made ready before the ride", () => {
  const { lassos, flying, draw, rope } = scene();
  lassos.warmUp();
  assert.ok(lassos.scene.children.every((m) => !m.visible));
  const ready = lassos.scene.children.length;
  draw(flying(100), 0, []);
  close(rope(0).s, 60, "the rope comes from behind");
  lassos.clear();
  assert.equal(lassos.all.size, 0);
  assert.equal(lassos.scene.children.length, ready);
});
