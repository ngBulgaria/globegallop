import { test } from "node:test";
import assert from "node:assert/strict";
import { milestonePassed } from "../../client/js/milestones.js";

test("crossing a 10 km mark passes that milestone", () => {
  assert.equal(milestonePassed(9_990, 10_005), 10);
  assert.equal(milestonePassed(29_999, 30_000), 30);
});

test("nothing passes without crossing a mark, or before the first look", () => {
  assert.equal(milestonePassed(10_005, 10_020), 0);
  assert.equal(milestonePassed(null, 10_005), 0);
  assert.equal(milestonePassed(10_005, 9_990), 0); // going back
  assert.equal(milestonePassed(5, 6), 0);
});

test("a big jump is a restore (saved km arriving), not riding", () => {
  assert.equal(milestonePassed(0, 25_000), 0);
});
