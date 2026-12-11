import { test } from "node:test";
import assert from "node:assert/strict";
import { Tips, TIPS } from "../../client/js/tips.js";

globalThis.document = { getElementById: () => null };

/// A Tips with stand-ins for the bubble and the settings.
function tips() {
  const text = { textContent: "" };
  const el = { hidden: true, querySelector: () => text };
  const learned = [];
  const settings = {
    values: { tips: true, learned },
    keys: { left: ["KeyA"], right: ["KeyD"], brake: ["KeyS"], kick: ["KeyK"], jump: ["KeyJ"], magic: ["KeyM"], sound: ["KeyN"] },
    learn: (id) => learned.push(id),
  };
  const t = new Tips({ el, settings, keyLabel: (c) => c.replace("Key", ""), touch: () => false });
  return { t, el, text, learned };
}

const riding = { mounted: true, rideTime: 3 };

test("the steer tip comes first, with the player's keys", () => {
  const { t, el, text } = tips();
  t.start(0);
  t.update(0, riding);
  assert.equal(el.hidden, false);
  assert.match(text.textContent, /A D steer, tap S to brake/);
});

test("steering both ways and braking learns the steer tip", () => {
  const { t, learned } = tips();
  t.did("left");
  t.did("right");
  assert.deepEqual(learned, []);
  t.did("brake");
  assert.deepEqual(learned, ["steer"]);
});

test("a tip shows for 5 s, then none for 10 s", () => {
  const { t, el } = tips();
  t.start(0);
  t.update(0, riding);
  t.update(5000, riding);
  assert.equal(el.hidden, true);
  t.update(14_000, riding);
  assert.equal(el.hidden, true);
  t.update(15_000, riding);
  assert.equal(el.hidden, false);
});

test("a tip seen 3 times is learned; one-time tips on the first showing", () => {
  const { t, learned } = tips();
  for (let k = 0; k < 3; k++) {
    t.start(k * 100_000);
    t.update(k * 100_000, riding);
  }
  assert.deepEqual(learned, ["steer"]);
  assert.ok(TIPS.find((x) => x.id === "down").once);
});

test("tips switched off show nothing", () => {
  const { t, el } = tips();
  t.settings.values.tips = false;
  t.start(0);
  t.update(0, riding);
  assert.equal(el.hidden, true);
});
