import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

// What the page's scripts look for as they load.
globalThis.location = { search: "", hash: "", protocol: "http:", host: "localhost" };
globalThis.document = { getElementById: () => ({ children: [], addEventListener() {} }), querySelectorAll: () => [], addEventListener() {} };
globalThis.matchMedia = () => ({ matches: false, addEventListener() {} });
globalThis.addEventListener ??= () => {};

const { app } = await import("../../client/js/app.js");
const { handleEvents } = await import("../../client/js/events.js");

test("a rider who isn't drawn yet makes no sound", () => {
  const played = [];
  app.game = { player_id: 1, rider_is_bot: () => true };
  app.sound = { play: (name, rider) => played.push([name, rider?.id]) };
  app.renderer = new Proxy({}, { get: (_, name) => (name === "cameras" ? app.renderer : () => {}) });
  const riders = [{ id: 1, s: 0, x: 0 }, { id: 2, s: 20, x: 1 }];
  handleEvents([{ type: "SpeedPad", rider: 2 }, { type: "SpeedPad", rider: 3 }], riders);
  assert.deepEqual(played, [["pad", 2]]);
});
