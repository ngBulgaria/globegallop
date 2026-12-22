// index.html asks for every file the game starts with at once (M39 A): the
// list has to name each module main.js needs, and nothing else.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";

const root = new URL("../../client/", import.meta.url);
const page = readFileSync(new URL("index.html", root), "utf8");

/// The modules `url` needs, itself included.
function modules(url, seen = new Set()) {
  if (seen.has(url.href)) return seen;
  seen.add(url.href);
  const source = readFileSync(url, "utf8");
  for (const [, from] of source.matchAll(/^\s*(?:import|export)\b[^"';]*?["'](\.[^"']+)["']/gm)) {
    modules(new URL(from, url), seen);
  }
  return seen;
}

test("the page preloads exactly the modules the game starts with", () => {
  const needed = [...modules(new URL("js/main.js", root))]
    .map((href) => href.slice(root.href.length))
    .filter((f) => !f.includes("/snippets/")); // tiny, and named after a hash
  const listed = [...page.matchAll(/<link rel="modulepreload" href="([^"]+)">/g)].map((m) => m[1]);
  assert.ok(needed.includes("vendor/three/three.core.js") && needed.length > 40, `${needed.length} modules found`);
  assert.deepEqual(listed.toSorted(), needed.toSorted());
});

test("the page preloads the WASM the way init() fetches it", () => {
  // Another mode or credentials than fetch()'s own, and it would be downloaded twice.
  const [, href] = page.match(/<link rel="preload" href="([^"]+\.wasm)" as="fetch" type="application\/wasm" crossorigin>/);
  assert.ok(existsSync(new URL(href, root)));
  const glue = readFileSync(new URL("pkg/gallop_shared.js", root), "utf8");
  assert.ok(glue.includes(`new URL('${href.split("/").pop()}', import.meta.url)`));
  assert.ok(glue.includes("fetch(module_or_path)"));
});
