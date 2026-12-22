// Graphics quality levels (M26 A): client/js/graphics.js.
import { test } from "node:test";
import assert from "node:assert/strict";

const { GRAPHICS, HIGH, LOOKS, LOW, MEDIUM, SHADOWS_ALL, SHADOWS_NONE, ladder, looksToReady, snapToTexels, startLevel } = await import(
  new URL("../../client/js/graphics.js", import.meta.url)
);

test("Auto starts touch screens at Medium and the rest at High; a chosen level is that level", () => {
  assert.equal(startLevel("auto", true), MEDIUM);
  assert.equal(startLevel("auto", false), HIGH);
  assert.equal(startLevel("low", false), LOW);
  assert.equal(startLevel("high", true), HIGH);
});

test("every level draws something; Low draws least", () => {
  assert.equal(LOOKS.length, 3);
  assert.equal(LOOKS[LOW].tufts, false);
  assert.ok(LOOKS[LOW].drawAhead < LOOKS[MEDIUM].drawAhead);
  assert.ok(LOOKS[LOW].dust < LOOKS[HIGH].dust);
  assert.deepEqual(GRAPHICS, ["auto", "high", "medium", "low"]);
});

const plain = (steps) => steps.map(({ level, ratio }) => ({ level, ratio }));

test("Auto gives up the glow and a little sharpness, then levels, then the rest of the sharpness", () => {
  assert.deepEqual(plain(ladder("auto", false, 4)), [
    { level: HIGH, ratio: 0 }, { level: HIGH, ratio: 1 }, { level: MEDIUM, ratio: 1 }, { level: LOW, ratio: 1 },
    { level: LOW, ratio: 2 }, { level: LOW, ratio: 3 },
  ]);
  assert.deepEqual(ladder("auto", true, 4).map((s) => s.level), [MEDIUM, MEDIUM, LOW, LOW, LOW]);
});

test("Auto on a screen with one sharpness only steps through levels", () => {
  const steps = ladder("auto", false, 1);
  assert.deepEqual(plain(steps), [{ level: HIGH, ratio: 0 }, { level: HIGH, ratio: 0 }, { level: MEDIUM, ratio: 0 }, { level: LOW, ratio: 0 }]);
  assert.deepEqual(steps.map((s) => s.glow), [true, false, false, false]);
});

test("only Auto turns the glow off, from its first step down", () => {
  assert.deepEqual(ladder("auto", false, 4).map((s) => s.glow), [true, false, false, false, false, false]);
  assert.ok(ladder("high", false, 4).every((s) => s.glow));
});

test("a chosen level only ever changes sharpness", () => {
  const steps = ladder("medium", false, 3);
  assert.deepEqual(plain(steps), [{ level: MEDIUM, ratio: 0 }, { level: MEDIUM, ratio: 1 }, { level: MEDIUM, ratio: 2 }]);
});

test("Low casts no real shadows, High casts the most, sharper and wider", () => {
  assert.equal(LOOKS[LOW].shadows, SHADOWS_NONE);
  assert.equal(LOOKS[HIGH].shadows, SHADOWS_ALL);
  assert.ok(LOOKS[MEDIUM].shadows > SHADOWS_NONE && LOOKS[MEDIUM].shadows < SHADOWS_ALL);
  assert.ok(LOOKS[HIGH].shadowMap > LOOKS[MEDIUM].shadowMap && LOOKS[HIGH].shadowRange > LOOKS[MEDIUM].shadowRange);
});

test("the shadow map moves in whole texels across the sun's rays, never along them", () => {
  const s = Math.SQRT1_2;
  const u = { x: s, y: 0, z: -s };
  const v = { x: 0.5, y: s, z: 0.5 }; // unit, at right angles to u
  const sun = { x: s * s, y: -s, z: s * s }; // at right angles to both
  const dot = (a, b) => a.x * b.x + a.y * b.y + a.z * b.z;
  for (const p of [{ x: 12.34, y: 5.6, z: -78.9 }, { x: -3.21, y: 0, z: 4.56 }]) {
    const before = { ...p };
    snapToTexels(p, u, v, 0.05);
    for (const axis of [u, v]) {
      const t = dot(p, axis) / 0.05;
      assert.ok(Math.abs(t - Math.round(t)) < 1e-6);
    }
    assert.ok(Math.abs(dot(p, sun) - dot(before, sun)) < 1e-9);
    assert.ok(Math.hypot(p.x - before.x, p.y - before.y, p.z - before.z) <= 0.05);
  }
});

const { GLOW_FROM, glowOf } = await import(new URL("../../client/js/glow.js", import.meta.url));

test("only High glows", () => {
  assert.deepEqual(LOOKS.map((l) => l.glow), [false, false, true]);
});

test("the brightest things glow, colourful ones a little more; the rest of the picture doesn't", () => {
  assert.equal(glowOf([0.5, 0.5, 0.5]), 0);
  assert.equal(glowOf([GLOW_FROM, GLOW_FROM, GLOW_FROM]), 0);
  assert.equal(glowOf([1, 1, 1]), 1); // the sun
  const orb = glowOf([0.71, 0.55, 1]);
  assert.ok(orb > 1, `${orb}`);
  assert.ok(glowOf([0.92, 0.92, 0.94]) < 0.4); // snow in the sun: only a little
});

test("before a ride Auto readies the shaders its steps may need, a chosen level none", () => {
  const names = (level, setting, touch) => looksToReady(LOOKS[level], ladder(setting, touch, 4)).map((l) => l.name);
  assert.deepEqual(names(HIGH, "auto", false), ["Low"]); // Medium's are High's
  assert.deepEqual(names(MEDIUM, "auto", true), ["Low"]);
  assert.deepEqual(names(LOW, "auto", true), ["Medium"]); // stepped down already
  assert.deepEqual(names(HIGH, "high", false), []);
  assert.deepEqual(names(LOW, "low", true), []);
});
