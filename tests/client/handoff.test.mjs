import { test } from "node:test";
import assert from "node:assert/strict";
import { safeBack, siteName } from "../../client/js/handoff.js";

test("after a hand-off a tab goes back only to a page of its own site", () => {
  assert.equal(safeBack("/"), "/");
  assert.equal(safeBack("/#profile"), "/#profile");
  assert.equal(safeBack("/airace/"), "/airace/");
  assert.equal(safeBack("//evil.example/"), "/");
  assert.equal(safeBack("/\\evil.example"), "/");
  for (const c of ["\t", "\n", "\r"]) {
    assert.equal(safeBack(`/${c}/evil.example`), "/");
    assert.equal(safeBack(`/a${c}`), "/");
  }
  assert.equal(safeBack("/#person=Ada%20L"), "/#person=Ada%20L");
  assert.equal(safeBack("https://evil.example/"), "/");
  assert.equal(safeBack("javascript:alert(1)"), "/");
  assert.equal(safeBack(null), "/");
});

test("the other site is named by its host name", () => {
  assert.equal(siteName("https://airace.fun"), "airace.fun");
  assert.equal(siteName("http://airace.localhost:8080"), "airace.localhost");
  assert.equal(siteName("nonsense"), "the other site");
});
