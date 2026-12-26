// The next race's line-up on airace.fun's front page (M32 B): client/airace/lineup.js.
import { test } from "node:test";
import assert from "node:assert/strict";

const { besideRider, lineup, lineupNote } = await import(new URL("../../client/airace/lineup.js", import.meta.url));

const schedule = {
  stable: [
    { number: 1, name: "Ironhoof", strategy: "closer", wins: 2, top3: 5, races: 9, form: [1, 4] },
    { number: 2, name: "Dustwind", strategy: "caster", wins: 0, top3: 0, races: 0, form: [] },
  ],
  riders: [{ name: "Ana", wins: 1, top3: 1, races: 3, form: [1, 7, 9] }],
};
const race = { id: 7, seats: 6, people: ["Ana", null], horses: ["Ironhoof", "Dustwind"] };

test("the favourite is first, everybody with their record and coefficient", () => {
  const odds = { race: 7, runners: [
    { key: "h1", name: "Ironhoof", horse: 1, person: false, win: 4.2 },
    { key: "h2", name: "Dustwind", horse: 2, person: false, win: 11 },
    { key: "s5", name: "Ana", horse: null, person: true, win: 3.1 },
    { key: "s6", name: null, horse: null, person: true, win: 12 },
  ] };
  const lines = lineup(race, odds, schedule);
  assert.deepEqual(lines.map((l) => l.key), ["s5", "h1", "h2", "s6"]);
  assert.deepEqual(lines[0], { key: "s5", name: "Ana", shown: true, horse: null, person: true, coded: false, strategy: "",
    wins: 1, top3: 1, races: 3, form: [1, 7, 9], win: 3.1 });
  assert.deepEqual([lines[1].strategy, lines[1].horse, lines[1].wins, lines[1].races], ["Closer", 1, 2, 9]);
  // Someone who isn't shown has no name, record or page.
  assert.deepEqual([lines[3].name, lines[3].shown, lines[3].races], ["A rider", false, 0]);
});

test("without this race's odds the schedule's names do, people first", () => {
  for (const odds of [null, { race: 8, runners: [] }]) {
    const lines = lineup(race, odds, schedule);
    assert.deepEqual(lines.map((l) => l.name), ["Ana", "A rider", "Ironhoof", "Dustwind"]);
    assert.deepEqual(lines.map((l) => l.horse), [null, null, 1, 2]);
    assert.ok(lines.every((l) => l.win === null));
  }
});

test("until the field is set the line-up may still change", () => {
  assert.match(lineupNote(race, false), /may still change.*4 of 6 seats are still free/);
  assert.match(lineupNote({ ...race, people: Array(6).fill("x") }, false), /All seats are taken/);
  assert.equal(lineupNote(race, true), "The field is set.");
});

test("◀ ▶ on the Watch page go to the rider a place ahead or behind, round the ends, past who is out", () => {
  const riders = [[4, false], [7, true], [2, false], [5, true], [1, true]].map(([id, riding]) => ({ id, riding }));
  assert.equal(besideRider(riders, 5, -1), 7);
  assert.equal(besideRider(riders, 5, 1), 1);
  assert.equal(besideRider(riders, 1, 1), 7);
  assert.equal(besideRider(riders, 7, -1), 1);
  assert.equal(besideRider(riders, 4, 1), 7); // who we followed has finished: the first still riding
  assert.equal(besideRider(riders.slice(0, 2), 7, 1), null);
  assert.equal(besideRider([], 7, 1), null);
});

test("a horse whose code an AI writes says so instead of its strategy, with a mark before its name", async () => {
  const { marked, rides, STRATEGIES } = await import(new URL("../../client/airace/lineup.js", import.meta.url));
  assert.equal(rides({ strategy: "closer", coded: true }), "AI-written");
  assert.equal(rides({ strategy: "closer", coded: false }), STRATEGIES.closer);
  assert.equal(rides(undefined), "");
  assert.equal(marked("Dustwind", { coded: true }), "🤖 Dustwind");
  assert.equal(marked("Ironhoof", { coded: false }), "Ironhoof");
  assert.equal(marked("Ana", { person: true, coded: undefined }), "🏇 Ana");
  assert.equal(marked("Ironhoof"), "Ironhoof");
  const stable = schedule.stable.map((h) => ({ ...h, coded: h.number === 2 }));
  assert.deepEqual(lineup(race, null, { ...schedule, stable }).map((l) => l.coded), [false, false, false, true]);
});
