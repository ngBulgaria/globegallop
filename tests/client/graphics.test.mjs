// Graphics quality levels (M26 A): client/js/graphics.js.
import { test } from "node:test";
import assert from "node:assert/strict";

const { GRAPHICS, HIGH, LOOKS, LOW, MEDIUM, ladder, startLevel } = await import(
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

test("Auto gives up a little sharpness, then levels, then the rest of the sharpness", () => {
  assert.deepEqual(ladder("auto", false, 4), [
    { level: HIGH, ratio: 0 }, { level: HIGH, ratio: 1 }, { level: MEDIUM, ratio: 1 }, { level: LOW, ratio: 1 },
    { level: LOW, ratio: 2 }, { level: LOW, ratio: 3 },
  ]);
  assert.deepEqual(ladder("auto", true, 4).map((s) => s.level), [MEDIUM, MEDIUM, LOW, LOW, LOW]);
});

test("Auto on a screen with one sharpness only steps through levels", () => {
  assert.deepEqual(ladder("auto", false, 1), [{ level: HIGH, ratio: 0 }, { level: MEDIUM, ratio: 0 }, { level: LOW, ratio: 0 }]);
});

test("a chosen level only ever changes sharpness", () => {
  const steps = ladder("medium", false, 3);
  assert.deepEqual(steps, [{ level: MEDIUM, ratio: 0 }, { level: MEDIUM, ratio: 1 }, { level: MEDIUM, ratio: 2 }]);
});
