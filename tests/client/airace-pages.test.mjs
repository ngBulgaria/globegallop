// airace.fun's pages and menu (M32 A): client/airace/pages.js and its page.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const dir = new URL("../../client/", import.meta.url);
const { PAGES, formButton, pageOf, raceLink } = await import(new URL("airace/pages.js", dir));
const html = readFileSync(new URL("airace/index.html", dir), "utf8");

test("every page has its address; anything else is the front page", () => {
  for (const page of Object.keys(PAGES)) assert.equal(pageOf(`#${page}`).page, page);
  assert.deepEqual(pageOf("#bet"), { page: "bet", menu: "bet" });
  assert.deepEqual(pageOf("#watch"), { page: "watch", menu: "next" });
  for (const hash of ["", "#", "#boards", "#nothing", "#toString", "#horse", "#horse="]) assert.equal(pageOf(hash).page, "next", hash);
});

test("a horse's and a person's page, under the button they belong to", () => {
  assert.deepEqual(pageOf("#horse=3"), { page: "record", menu: "horses", kind: "horse", value: "3" });
  assert.deepEqual(pageOf("#person=A%20%3D%20b"), { page: "record", menu: "horses", kind: "person", value: "A = b" });
  assert.equal(pageOf("#person=100%").value, "100%"); // a broken link doesn't throw
});

test("a past race is watched on the Watch page, by its number", () => {
  assert.deepEqual(pageOf("#replay=12"), { page: "watch", menu: "past", kind: "replay", value: "12" });
  assert.deepEqual(pageOf("#highlights=7"), { page: "watch", menu: "past", kind: "highlights", value: "7" });
  for (const hash of ["#replay", "#replay=", "#replay=x", "#highlights=1&2"]) assert.equal(pageOf(hash).page, "next", hash);
});

test("the page has every page once, a menu button for each, and all its links lead somewhere", () => {
  const all = (re) => [...html.matchAll(re)].map((m) => m[1]);
  assert.deepEqual(all(/ data-page="(\w+)"/g).sort(), [...Object.keys(PAGES), "record"].sort());
  assert.deepEqual(all(/ data-menu="(\w+)"/g).sort(), Object.keys(PAGES).filter((p) => p !== "watch").sort());
  for (const hash of all(/href="#(\w+)"/g)) assert.ok(Object.hasOwn(PAGES, hash), hash);
});

test("the scripts find everything they look for on the page, each id once", () => {
  const ids = [...html.matchAll(/ id="([\w-]+)"/g)].map((m) => m[1]);
  assert.equal(new Set(ids).size, ids.length);
  for (const file of ["airace", "lineup", "past", "watch", "replay", "bets", "records", "airace-account"]) {
    const js = readFileSync(new URL(`airace/${file}.js`, dir), "utf8");
    for (const [, id] of js.matchAll(/\$\("([\w-]+)"\)/g)) assert.ok(ids.includes(id), `${file}.js: ${id}`);
  }
});

test("Race yourself opens the featured race in Globe Gallop, saying if there is a sign-in to bring", () => {
  assert.equal(raceLink(null, false), "https://globegallop.fun/#featured");
  assert.equal(raceLink("http://localhost:8080", true), "http://localhost:8080/#featured=airace");
});

test("the top bar shows your coins, Race yourself is only in the next race, the odds have no Form column", () => {
  const bar = html.slice(html.indexOf("<header"), html.indexOf("</header>"));
  assert.match(bar, / id="wallet"/);
  assert.doesNotMatch(bar, /data-race-yourself/);
  assert.equal([...html.matchAll(/data-race-yourself/g)].length, 1);
  const odds = html.slice(html.indexOf("oddsbook"), html.indexOf('id="odds"'));
  assert.deepEqual([...odds.matchAll(/<th>([^<]+)</g)].map((m) => m[1]), ["Runner", "Win", "Top 3"]);
});

test("the Horses page's lists have no Form column; a tap opens one form at a time, over both", () => {
  const heads = (id) => {
    const table = html.slice(html.lastIndexOf("<table", html.indexOf(`id="${id}"`)), html.indexOf(`id="${id}"`));
    return [...table.matchAll(/<th>([^<]+)</g)].map((m) => m[1]);
  };
  assert.deepEqual(heads("horses"), ["Horse", "Won", "Top 3"]);
  assert.deepEqual(heads("riders"), ["Rider", "Races", "Won", "Top 3"]);

  // Enough of a page for formButton.
  const made = [];
  const element = (tag) => {
    const e = { tag, dataset: {}, attributes: {}, children: [], append: (...c) => e.children.push(...c),
      setAttribute: (k, v) => (e.attributes[k] = v), addEventListener: (_, f) => (e.click = f) };
    made.push(e);
    return e;
  };
  const before = globalThis.document;
  globalThis.document = { createElement: element, querySelectorAll: () => made.filter((e) => e.className === "runner") };
  try {
    const [horse, person] = [formButton("horse 1", "closer", " · form 1-4"), formButton("person Ana", "form", " 1-7-9")];
    assert.equal(horse.children[0].children[0].textContent, " · form 1-4");
    const open = () => [horse, person].map((b) => b.attributes["aria-expanded"]);
    assert.deepEqual(open(), ["false", "false"]);
    horse.click();
    assert.deepEqual(open(), ["true", "false"]);
    person.click();
    assert.deepEqual(open(), ["false", "true"]);
    assert.equal(formButton("person Ana", "form", " 1-7-9").attributes["aria-expanded"], "true"); // drawn again: still open
    person.click();
    assert.deepEqual(open(), ["false", "false"]);
  } finally {
    globalThis.document = before;
  }
});

test("the race is loaded only by the Watch page: no frame has an address of its own", () => {
  assert.equal([...html.matchAll(/<iframe/g)].length, 1);
  assert.doesNotMatch(html, /<iframe[^>]* src=/);
  assert.ok(html.indexOf("<iframe") > html.indexOf('data-page="watch"') && html.indexOf("<iframe") < html.indexOf('data-page="bet"'));
});

test("the broadcast's picture is the race alone; its cameras, whom to follow and the riders are on the page under it", async () => {
  const { SHOTS } = await import(new URL("js/camera.js", dir));
  const live = html.slice(html.indexOf('id="watch-live"'), html.indexOf('id="watch-none"'));
  const cameras = [...live.matchAll(/data-camera="(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(cameras, ["auto", ...SHOTS.map((_, k) => String(k))]);
  for (const id of ["tv-ahead", "tv-behind", "tv-leader", "tv-riders"]) assert.ok(live.indexOf(`id="${id}"`) > live.indexOf("</iframe>"), id);
  const css = readFileSync(new URL("game.css", dir), "utf8");
  const hidden = css.slice(css.indexOf("html.tv #touch"), css.indexOf("display: none !important", css.indexOf("html.tv #touch")));
  for (const id of ["hud", "feed", "standings", "watchbar", "results"]) assert.match(hidden, new RegExp(`html\\.tv #${id}\\b`), id);
});
