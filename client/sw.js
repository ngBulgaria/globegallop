// Service worker (M12). The server serves this file as /sw.js with two
// lines in front of it (server/src/sw.rs):
//   const VERSION = "...";  a hash of every client file: any change, a new worker
//   const FILES = {...};    the game's files, relative to this script, and the
//                           SHA-256 of each
//
// Online, the game's files come from the server (the browser asks whether
// each is still the same), so a page always opens on the newest version and
// never has to reload into it (user, 2026-12-12). The worker keeps every
// game file in one cache per version, so the page, JS, WASM and three.js
// match when there is no network: then they come from the cache and the
// game rides offline with bots, as it does whenever the server can't be
// reached. Everything else (the game connection, /healthz, sign-in, the
// connection test page) goes straight to the network and is never cached.
// The cache holds only the game's own files: nothing personal.

/* global VERSION, FILES */
const CACHE = `gallop-${VERSION}`;
const BASE = new URL("./", self.location).href;
const URLS = new Set(Object.keys(FILES).map((f) => new URL(f, BASE).href));
const INDEX = new URL("index.html", BASE).href;

self.addEventListener("install", (event) => {
  // One file missing fails the install, so a half-filled cache is never used.
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) => Promise.all(Object.entries(FILES).map(([file, hash]) => add(cache, file, hash))))
      .then(() => self.skipWaiting()),
  );
});

/// Puts a file into the cache, downloading it only if this device doesn't
/// have it yet: from the version before, else from what the page itself just
/// loaded (`no-cache`: the server is asked whether it is still the same),
/// else fresh. The hash decides, so files of two versions never mix.
async function add(cache, file, hash) {
  const url = new URL(file, BASE).href;
  const sources = [
    () => caches.match(url),
    () => fetch(url, { cache: "no-cache" }),
    () => fetch(url, { cache: "reload" }),
  ];
  for (const source of sources) {
    const response = await source();
    if (response?.ok && (await sha256(response.clone())) === hash) return cache.put(url, response);
  }
  throw new Error(`${file} is not the one this version needs`);
}

async function sha256(response) {
  const digest = await crypto.subtle.digest("SHA-256", await response.arrayBuffer());
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

self.addEventListener("activate", (event) => {
  // Take over open pages and drop older versions.
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k.startsWith("gallop-") && k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  url.search = ""; // ?offline, ?seed=... are the page's business
  url.hash = "";
  let key = url.href;
  if (request.mode === "navigate" && key === BASE) key = INDEX;
  if (!URLS.has(key)) return; // not a game file: the network, as usual
  event.respondWith(newestFirst(request, key));
});

/// The server's file, or with no network (or no good answer) this
/// version's copy.
async function newestFirst(request, key) {
  let response;
  try {
    response = await fetch(request);
    if (response.ok) return response;
  } catch {}
  const cached = await (await caches.open(CACHE)).match(key);
  return cached ?? response ?? Response.error();
}
