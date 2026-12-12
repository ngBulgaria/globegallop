// The service worker: what it downloads, for a first visit and for an update.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const SOURCE = readFileSync(new URL("../../client/sw.js", import.meta.url), "utf8");
const BASE = "https://game.test/";
const sha = (text) => createHash("sha256").update(text).digest("hex");

/// A browser's caches, kept from one version of the worker to the next.
function makeCaches() {
  const all = new Map();
  const opened = (name) => ({
    match: async (url) => all.get(name).get(url)?.clone(),
    put: async (url, response) => void all.get(name).set(url, response),
  });
  return {
    open: async (name) => {
      if (!all.has(name)) all.set(name, new Map());
      return opened(name);
    },
    match: async (url) => [...all.values()].find((c) => c.has(url))?.get(url).clone(),
    keys: async () => [...all.keys()],
    delete: async (name) => all.delete(name),
  };
}

/// Runs the worker of a version with these `files`; `serve(file, mode)` is
/// what the server answers. Returns what was asked for, and how a page
/// opens a file (`offline`: with no network).
async function install(caches, version, files, serve) {
  const asked = [];
  const handlers = {};
  let online = true;
  const self = {
    location: `${BASE}sw.js`,
    addEventListener: (type, fn) => (handlers[type] = fn),
    skipWaiting: async () => {},
    clients: { claim: async () => {} },
  };
  const fetch = async (request, { cache } = {}) => {
    if (!online) throw new TypeError("Failed to fetch");
    const file = (request.url ?? request).slice(BASE.length);
    asked.push(`${file} ${cache}`);
    const text = serve(file, cache);
    return text === undefined ? new Response("", { status: 404 }) : new Response(text);
  };
  const hashes = Object.fromEntries(Object.entries(files).map(([f, text]) => [f, sha(text)]));
  const script = `const VERSION = "${version}";\nconst FILES = ${JSON.stringify(hashes)};\n${SOURCE}`;
  vm.runInNewContext(script, { self, caches, fetch, crypto, URL, Response, Set });
  const run = async (type) => {
    let done;
    handlers[type]({ waitUntil: (promise) => (done = promise) });
    await done;
  };
  await run("install");
  await run("activate");
  const open = async (file, { offline = false } = {}) => {
    online = !offline;
    let answer;
    const request = { method: "GET", mode: "no-cors", url: BASE + file };
    handlers.fetch({ request, respondWith: (promise) => (answer = promise) });
    return (await answer)?.text();
  };
  return { asked, open };
}

const V1 = { "index.html": "page", "js/main.js": "main 1", "vendor/three.js": "three" };

test("an update downloads only the files that changed", async () => {
  const caches = makeCaches();
  const first = await install(caches, "v1", V1, (file) => V1[file]);
  // `no-cache`: what the page just loaded is used again.
  assert.deepEqual(first.asked.sort(), ["index.html no-cache", "js/main.js no-cache", "vendor/three.js no-cache"]);
  const V2 = { ...V1, "js/main.js": "main 2", "js/new.js": "new" };
  const second = await install(caches, "v2", V2, (file) => V2[file]);
  assert.deepEqual(second.asked.sort(), ["js/main.js no-cache", "js/new.js no-cache"]);
  for (const [file, text] of Object.entries(V2)) assert.equal(await second.open(file, { offline: true }), text);
  assert.deepEqual(await caches.keys(), ["gallop-v2"], "the old version is gone");
});

test("an old copy in the browser's own cache is not used", async () => {
  const caches = makeCaches();
  const serve = (file, mode) => (file === "js/main.js" && mode !== "reload" ? "main 0" : V1[file]);
  const worker = await install(caches, "v1", V1, serve);
  assert.equal(await worker.open("js/main.js", { offline: true }), "main 1");
});

test("online a page gets the server's newest files, offline this version's", async () => {
  const caches = makeCaches();
  let served = V1;
  const worker = await install(caches, "v1", V1, (file) => served[file]);
  // A new version on the server, its worker not installed yet.
  served = { ...V1, "js/main.js": "main 2" };
  assert.equal(await worker.open("js/main.js"), "main 2");
  assert.equal(await worker.open("js/main.js", { offline: true }), "main 1");
  // A file the server can't give comes from the cache.
  served = {};
  assert.equal(await worker.open("index.html"), "page");
});

test("a version that can't be had whole is not installed", async () => {
  const caches = makeCaches();
  await install(caches, "v1", V1, (file) => V1[file]);
  const V2 = { ...V1, "js/main.js": "main 2" };
  // The server still has the old file, or none.
  await assert.rejects(install(caches, "v2", V2, (file) => V1[file]), /js\/main\.js/);
  await assert.rejects(install(caches, "v2", V2, () => undefined), /js\/main\.js/);
});

test("anything but the game's files goes to the network", async () => {
  const worker = await install(makeCaches(), "v1", V1, (file) => V1[file]);
  assert.equal(await worker.open("healthz"), undefined);
  assert.equal(await worker.open("auth/me"), undefined);
});
