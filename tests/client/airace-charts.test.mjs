// airace.fun's charts (M30 E2): client/airace/charts.js.
import { test } from "node:test";
import assert from "node:assert/strict";

const { ordinal } = await import(new URL("../../client/airace/charts.js", import.meta.url));

test("places read as 1st, 2nd, 3rd, 4th ... 11th, 12th", () => {
  assert.deepEqual([1, 2, 3, 4, 11, 12, 21, 22, 23, 111].map(ordinal), [
    "1st", "2nd", "3rd", "4th", "11th", "12th", "21st", "22nd", "23rd", "111th",
  ]);
});
