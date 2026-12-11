import { test } from "node:test";
import assert from "node:assert/strict";
import { nameFor } from "../../client/js/names.js";

test("every client gives a rider the same made-up name", () => {
  assert.equal(nameFor(7), nameFor(7));
  assert.match(nameFor(7), /^[A-Z][a-z]+ [A-Z][a-z]+$/);
});

test("made-up names vary between riders", () => {
  const names = new Set(Array.from({ length: 50 }, (_, id) => nameFor(id)));
  assert.ok(names.size > 40, `only ${names.size} different names for 50 riders`);
});
