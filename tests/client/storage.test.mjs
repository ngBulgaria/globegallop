import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
const { consent, canSave, setConsent, load, save } = await import("../../client/js/storage.js");

test("before the cookie choice, values live in memory only", () => {
  assert.equal(consent(), null);
  assert.equal(canSave(), false);
  save("gallop.name", "Rider");
  assert.equal(load("gallop.name"), "Rider");
  assert.equal(localStorage.getItem("gallop.name"), null);
});

test("accepting writes what was kept; declining removes it but keeps the choice", () => {
  setConsent("yes");
  assert.equal(canSave(), true);
  assert.equal(localStorage.getItem("gallop.name"), "Rider");
  save("gallop.best_m", 1200);
  assert.equal(localStorage.getItem("gallop.best_m"), "1200");

  setConsent("no");
  assert.equal(consent(), "no");
  assert.equal(localStorage.getItem("gallop.name"), null);
  assert.equal(localStorage.getItem("gallop.best_m"), null);
  assert.equal(localStorage.getItem("gallop.consent"), "no");
  assert.equal(load("gallop.name"), "Rider"); // still there for this visit
  save("gallop.name", null);
  assert.equal(load("gallop.name"), null);
});
