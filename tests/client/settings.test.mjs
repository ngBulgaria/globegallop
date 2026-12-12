import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
const { keyLabel, cleanKeys, cleanSettings, DEFAULT_KEYS } = await import("../../client/js/settings.js");

test("key codes are shown the way people know them", () => {
  assert.equal(keyLabel("KeyA"), "A");
  assert.equal(keyLabel("Digit7"), "7");
  assert.equal(keyLabel("ArrowLeft"), "←");
  assert.equal(keyLabel("Numpad4"), "Num 4");
  assert.equal(keyLabel("ShiftLeft"), "Shift L");
  assert.equal(keyLabel("Space"), "Space");
  assert.equal(keyLabel(undefined), "");
});

test("no saved keys means the defaults", () => {
  assert.deepEqual(cleanKeys(undefined), DEFAULT_KEYS);
});

test("saved keys: bad codes and reserved keys dropped, a key used twice kept by the first action", () => {
  const keys = cleanKeys({ left: ["KeyQ", "Escape", "bad code!"], right: ["KeyQ", "KeyE"], jump: [], extra: ["KeyZ"] });
  assert.deepEqual(keys.left, ["KeyQ"]);
  assert.deepEqual(keys.right, ["KeyE"]);
  assert.deepEqual(keys.jump, []); // saved empty on purpose
  assert.equal(keys.extra, undefined);
});

test("an action missing from the save gets only defaults nobody uses", () => {
  const keys = cleanKeys({ left: ["KeyK"] }); // K is kick's default
  assert.deepEqual(keys.left, ["KeyK"]);
  assert.deepEqual(keys.kick, []);
  assert.deepEqual(keys.right, DEFAULT_KEYS.right);
});

test("settings: bad values become defaults, volume snaps to 5% steps", () => {
  const s = cleanSettings({ volume: 0.33, vibrate: "yes", tips: false, learned: ["kick", "kick", "BAD", 3], x: 1 });
  assert.equal(s.volume, 0.35);
  assert.equal(s.vibrate, true);
  assert.equal(s.tips, false);
  assert.deepEqual(s.learned, ["kick"]);
  assert.equal(s.x, undefined);
  assert.equal(cleanSettings(null).volume, 1);
  assert.equal(cleanSettings({ volume: 7 }).volume, 1);
});

test("settings: the graphics level is one of the four, Auto otherwise", () => {
  assert.equal(cleanSettings(null).graphics, "auto");
  assert.equal(cleanSettings({ graphics: "low" }).graphics, "low");
  assert.equal(cleanSettings({ graphics: "ultra" }).graphics, "auto");
});
