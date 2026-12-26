// The horses' agent (M31 C): what a model is told, reading its answer, decisions.md, asking, the pull request.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { ask } from "../../agent/ask.mjs";
import { entry, recent, withEntry } from "../../agent/decisions.mjs";
import { firstMessage, namesItself, parseAnswer, problemWith, shortly } from "../../agent/prompt.mjs";
import { body, title } from "../../agent/pull-request.mjs";
import { lastRaces, raceLines } from "../../agent/races.mjs";

const horse = { number: 3, name: "Ironhoof", strategy: "brawler", settings: { kicks: 6 } };
const report = (pace, failed = []) => ({
  passed: failed.length === 0,
  checks: ["rocks", "mud"].map((name) => ({
    name, about: `gets around ${name}`, passed: !failed.includes(name), good: failed.includes(name) ? 12 : 40, of: 40, needed: 34,
    failures: failed.includes(name) ? [{ track: 2, at: [80.4, 3.21], what: "thrown off by a rock" }] : [],
  })),
  raced: { pace, slowest: 41, place: 5.5, won: 4, first_three: 12, races: 48 },
});
const answer = (code) => `Sure.\n<changes>\nBrakes earlier.\n</changes>\n<notes>\nTry vines.\n</notes>\n<code>\n${code}\n</code>`;
const CODE = "use gallop_horse_api::*;\npub fn ride(v: &View, m: &mut Memory) -> Answer { Answer::default() }";

test("an answer's three parts are read, a fence round the code too", () => {
  const plain = parseAnswer(answer(CODE));
  assert.deepEqual(plain, { changes: "Brakes earlier.", notes: "Try vines.", code: CODE + "\n" });
  assert.deepEqual(parseAnswer(answer("```rust\n" + CODE + "\n```")), plain);
});

test("an answer that is no use says why", () => {
  assert.match(parseAnswer("I would rather not.").problem, /no <code>/);
  assert.match(parseAnswer(answer(CODE).replace("</code>", "")).problem, /cut off/);
  assert.match(parseAnswer(answer("fn other() {}")).problem, /pub fn ride/);
  assert.match(parseAnswer(answer(CODE + "\n//" + "x".repeat(65_536))).problem, /64 KB/);
});

test("a model learns what was wrong: the build, the test, or slower than before", () => {
  const now = report(40.5);
  const cases = [
    [{ build: "noise\nerror: ride.rs: line 2: `while` may never end\nerror: failed to run custom build" }, /`while` may never end/],
    [{ report: report(40.1, ["rocks"]) }, /rocks.*12 of 40/],
    [{ report: report(40.9) }, /slower/],
  ];
  for (const [result, expected] of cases) {
    assert.match(problemWith(result, now, false), expected);
    assert.match(shortly(result, now, false), expected);
  }
  assert.match(problemWith(cases[1][0], now, false), /road 2, 80 m, 3.2 s: thrown off by a rock/);
  assert.equal(problemWith({ report: report(40.4) }, now, false), null);
  assert.equal(shortly({ report: report(40.4) }, now, false), null);
  assert.equal(problemWith({ report: report(40.9) }, now, true), null, "a first version only has to pass the test");
});

test("the first message has the rules, the crate, the marks and the horse's past, or an example to learn from", () => {
  const given = { brief: "BRIEF", api: "API", horse, report: report(40.5), races: ["3 x 3 km: place 4"], example: "EXAMPLE" };
  const later = firstMessage({ ...given, code: "MY CODE", decisions: "## 2026-12-26\nbraked" });
  for (const part of ["BRIEF", "API", "rocks (34 of 40", "Ironhoof", "MY CODE", "braked", "place 4"]) assert.ok(later.includes(part), part);
  assert.ok(!later.includes("EXAMPLE"));
  const first = firstMessage({ ...given, code: "", decisions: "" });
  assert.ok(first.includes("EXAMPLE") && first.includes("kicks riders beside it"));
});

test("a model's or maker's name is noticed, words like it aren't", () => {
  assert.ok(namesItself("Written by Acme.", "acme/rocket-5:free"));
  assert.ok(namesItself("// Rocket 5 rides", "acme/rocket-5:free"));
  assert.ok(!namesItself("a free line past the rockets", "acme/rocket-5:free"));
});

test("decisions.md grows newest first, and a model is shown whole entries only", () => {
  const about = { horse, changes: "# Big\nJumps.", notes: "Next: vines.", before: report(40.5), after: report(40.2) };
  const first = withEntry("", horse, entry({ ...about, date: "2026-12-28", first: true, failed: ["failed rocks (12 of 40)"] }));
  const both = withEntry(first, horse, entry({ ...about, date: "2027-01-04", first: false, failed: [] }));
  assert.ok(both.startsWith("# Decisions of Ironhoof\n"));
  assert.deepEqual(both.match(/^#+ .*/gm), ["# Decisions of Ironhoof", "## 2027-01-04", "## 2026-12-28, its first code"]);
  assert.ok(first.includes("strategy brawler (kicks 6)") && first.includes("Try 1 wasn't good enough: failed rocks"));
  assert.ok(first.includes("Before: Its 48 races: 40.50") && first.includes("After: Its 48 races: 40.20"));
  assert.match(recent(both), /^## 2027-01-04[^]*## 2026-12-28/);
  const short = recent(both, 900);
  assert.ok(short.includes("2027-01-04") && !short.includes("2026-12-28") && short.endsWith("(Older versions left out.)"));
  assert.equal(recent(""), "");
});

const stream = (...events) => new Response(events.map((e) => `: waiting\n\ndata: ${typeof e === "string" ? e : JSON.stringify(e)}\n\n`).join(""));
const piece = (content) => ({ choices: [{ delta: { content } }] });

test("an answer comes in pieces; a busy model is asked again, a wrong key isn't; errors don't name the model", async () => {
  const replies = [new Response("acme/rocket is busy", { status: 429 }), stream(piece("Hel"), { error: { message: "broke" } }), stream(piece("Hel"), piece("lo"), "[DONE]")];
  const said = [];
  const how = { key: "k", log: (l) => said.push(l), pause: async () => {} };
  assert.equal(await ask("acme/rocket", [], { ...how, fetcher: async () => replies.shift() }), "Hello");
  assert.equal(said.length, 2);
  assert.ok(!said.join().includes("rocket"));
  let asked = 0;
  const refused = async () => { asked++; return new Response("no", { status: 401 }); };
  await assert.rejects(ask("acme/rocket", [], { ...how, fetcher: refused }), /didn't answer: 401/);
  assert.equal(asked, 1);
});

test("whatever goes wrong, the public log has only our own words", async () => {
  const busy = { error: { message: "Provider returned error", code: 429, metadata: { raw: "wonder-9 is busy", provider_name: "Acme" } } };
  const cases = [
    [async () => new Response(JSON.stringify(busy), { status: 429 }), /429: busy/],
    [async () => new Response('{"error":{"message":"No endpoints found for acme/wonder-9."}}', { status: 404 }), /404: no such model/],
    [async () => new Response("Acme is down", { status: 502 }), /502: trouble/],
    [async () => stream(piece("Hel"), { error: { code: 502, message: "Acme broke" } }), /502: trouble/],
    [async () => stream({ error: { code: "acme_overloaded", message: "Acme broke" } }), /it broke off/],
    [async () => stream('{"model":"acme/wonder-9", oops'), /the connection failed/],
    [async () => { throw new TypeError("getaddrinfo acme.example"); }, /the connection failed/],
    [async () => { throw new DOMException("wonder-9 timed out", "TimeoutError"); }, /it took too long/],
  ];
  for (const [fetcher, expected] of cases) {
    const said = [];
    const how = { key: "k", log: (l) => said.push(l), pause: async () => {}, fetcher };
    const error = await ask("acme/wonder-9:free", [], how).then(() => assert.fail("no error"), (e) => e);
    assert.match(error.message, expected);
    assert.doesNotMatch([...said, error.message, error.stack].join("\n"), /acme|wonder/i);
  }
});

test("a horse's real races in a line each; without them the agent goes on", async () => {
  const runner = {
    place: 2, grid: 5, horse: { number: 3 }, by_code: true, finish_s: 121.5, place_at_km: [4, 3], knocked_off: 1, falls: { rock: 1 },
    stumbles: {}, spells_cast: { wind: 2 }, speed_pads: 3, slingshots: 4, good_landings: 5,
  };
  const race = { laps: 1, lap_km: 3, runners: [{ place: 1, horse: null, finish_s: 120 }, runner] };
  const [line, ...more] = raceLines([race, { ...race, runners: [] }], 3);
  assert.equal(more.length, 0);
  assert.match(line, /1 x 3 km: place 2 of 2 \(from 5 on the grid\), 1.5 s behind the winner; .*falls: 1 rock; stumbles: none; spells cast: 2 wind/);
  assert.deepEqual(await lastRaces(3, () => {}, async () => new Response("", { status: 404 })), []);
});

test("the pull request quotes the models' words in blocks they can't end", () => {
  const words = "Faster. @somebody ![x](http://x)\n````\n# mine";
  const about = { number: 3, horse, first: true, changes: words, before: report(40.5), after: report(40.2) };
  assert.equal(title(about), "Ironhoof (3): its first code");
  const text = body(about);
  assert.ok(text.includes("ok   rocks: 40 of 40"));
  const outside = text.split(/^````(?:text)?$/m).filter((_, k) => k % 2 === 0).join("");
  assert.ok(!outside.includes("@somebody") && !outside.includes("# mine"));
});

const AGENT = fileURLToPath(new URL("../../agent/", import.meta.url));

test("the agent works on all horses that have a model, or on one of them", () => {
  const list = (...which) => spawnSync("node", [join(AGENT, "agent.mjs"), "--list", ...which], {
    encoding: "utf8", env: { ...process.env, HORSE_MODELS: "4=acme/rocket:free 7=acme/wonder:free" },
  });
  assert.equal(list().stdout, "[4,7]\n");
  assert.equal(list("all").stdout, "[4,7]\n");
  assert.equal(list("7").stdout, "[7]\n");
  const none = list("5");
  assert.equal(none.status, 2);
  assert.match(none.stderr, /horse 5 has no model/);
});

test("each horse gets a pull request of its own, which changes only its folder; one that fails doesn't stop the others", () => {
  const dir = mkdtempSync(join(tmpdir(), "gallop-agent-"));
  try {
    const [repo, bin] = [join(dir, "repo"), join(dir, "bin")];
    const git = (...args) => execFileSync("git", args, { cwd: repo, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
    for (const d of [repo, bin]) mkdirSync(d);
    execFileSync("git", ["init", "--quiet", "--bare", join(dir, "origin")]);
    cpSync(AGENT, join(repo, "agent"), { recursive: true });
    writeFileSync(join(repo, ".gitignore"), "target\n");
    for (const folder of ["03-ironhoof", "04-dustwind", "05-rainbow"]) {
      mkdirSync(join(repo, "horses", folder), { recursive: true });
      writeFileSync(join(repo, "horses", folder, "horse.json"), "{}");
      const passed = join(repo, "target/agent/passed", folder.slice(0, 2));
      mkdirSync(join(passed, "horses", folder), { recursive: true });
      for (const name of ["ride.rs", "decisions.md"]) writeFileSync(join(passed, "horses", folder, name), `${name} of ${folder}`);
      const about = { number: Number(folder.slice(0, 2)), folder, horse: { name: folder }, first: true, changes: "Faster.", before: report(40.5), after: report(40.2) };
      writeFileSync(join(passed, "about.json"), JSON.stringify(about));
    }
    git("init", "--quiet", "-b", "develop");
    git("remote", "add", "origin", join(dir, "origin"));
    git("add", ".");
    git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "--quiet", "-m", "start");
    // In place of GitHub: 04 has one open (number 12), 03 can't be made.
    const said = join(dir, "said");
    writeFileSync(join(bin, "gh"), `#!/bin/sh
echo "$*" >> "${said}"
case "$*" in *"pr list"*04-dustwind*) echo 12 ;; *"pr create"*03-ironhoof*) exit 1 ;; esac
`);
    chmodSync(join(bin, "gh"), 0o755);
    const done = spawnSync("node", ["agent/pull-request.mjs"], { cwd: repo, encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}` } });
    assert.equal(done.status, 1, "it says that one failed");
    for (const folder of ["04-dustwind", "05-rainbow"]) {
      const files = git("diff", "--name-only", "develop", `origin/horses/${folder}`).split("\n");
      assert.deepEqual(files, [`horses/${folder}/decisions.md`, `horses/${folder}/ride.rs`]);
      assert.equal(git("rev-list", "--count", `develop..origin/horses/${folder}`), "1");
    }
    const calls = readFileSync(said, "utf8");
    assert.match(calls, /pr edit 12 --title 04-dustwind \(4\): its first code/);
    assert.match(calls, /pr create --base develop --head horses\/05-rainbow/);
    assert.match(calls, /workflow run check.yml --ref horses\/05-rainbow/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
