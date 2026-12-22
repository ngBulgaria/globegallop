import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
const { keyLabel, cleanKeys, cleanSettings, DEFAULT_KEYS, LatestSaver } = await import("../../client/js/settings.js");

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

test("the account gets only the last of quick changes, one save at a time", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const settled = () => new Promise(setImmediate);
  const sent = [];
  let answer;
  const saver = new LatestSaver((v) => (sent.push(v), new Promise((done) => (answer = done))), 500);
  for (const v of [1, 2, 3]) {
    saver.push(v);
    t.mock.timers.tick(499);
  }
  assert.deepEqual(sent, []);
  assert.ok(saver.waiting);
  t.mock.timers.tick(1);
  assert.deepEqual(sent, [3]);
  // A change while that one is on its way waits for the answer.
  saver.push(4);
  t.mock.timers.tick(500);
  assert.deepEqual(sent, [3]);
  answer();
  await settled();
  assert.deepEqual(sent, [3, 4]);
  answer();
  await settled();
  assert.equal(saver.waiting, false);
  // Signed out before it went: not sent. The page closing: sent at once.
  saver.push(5);
  saver.drop();
  t.mock.timers.tick(500);
  saver.push(6);
  saver.flush();
  t.mock.timers.tick(500);
  assert.deepEqual(sent, [3, 4, 6]);
});
