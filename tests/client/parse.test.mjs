import { test } from "node:test";
import assert from "node:assert/strict";
import { parseRiders, parseOrbs, parseEntities, parseRace, phoneRows, raceRows, standingLine } from "../../client/js/parse.js";

test("riders come out of the flat array in order, with flags as booleans", () => {
  const stride = 17; // longer than the fields read: extra numbers are skipped
  const one = (id, mounted) => [id, 100 + id, -1, 20, 3, mounted, 0, 99, 0.5, 19, 1, 0.2, -1, 0, 7, 4, 42];
  const riders = parseRiders([...one(5, 1), ...one(9, 0)], stride);
  assert.equal(riders.length, 2);
  assert.deepEqual(riders[0], {
    id: 5, s: 105, x: -1, speed: 20, gait: 3, mounted: true, running: false, horseS: 99, horseX: 0.5,
    horseSpeed: 19, kicking: true, kickTime: 0.2, kickSide: -1, height: 0, streak: 7, effects: 4,
  });
  assert.equal(riders[1].id, 9);
  assert.equal(riders[1].mounted, false);
});

test("only orbs that are there are kept", () => {
  assert.deepEqual(parseOrbs([10, 1, 1, 20, -2, 0, 30, 3, 1]), [{ s: 10, x: 1 }, { s: 30, x: 3 }]);
});

test("road entities have their seven fields", () => {
  assert.deepEqual(parseEntities([1, 50, 2, 3.5, 7, 0, 12]), [
    { kind: 1, s: 50, x: 2, ttl: 3.5, owner: 7, phase: 0, id: 12 },
  ]);
});

test("standings lines: empty rows (id -1) are null", () => {
  const a = [4, 1.5, 30, 0, 1, 2, -1, 0, 0, 0, 0, 0];
  assert.deepEqual(standingLine(a, 0, 6), { id: 4, km: 1.5, ds: 30, mounted: true, secs: 2 });
  assert.equal(standingLine(a, 1, 6), null);
  assert.equal(standingLine(a, 2, 6), null);
});

test("phones list 4 riders around you: 2 and 2, the other side filling up", () => {
  const rows = (ahead, behind) => {
    const r = phoneRows(["a1", "a2", "a3", "a4"].slice(0, ahead), ["b1", "b2", "b3", "b4"].slice(0, behind));
    return [r.ahead.join(" "), r.behind.join(" ")];
  };
  assert.deepEqual(rows(4, 4), ["a1 a2", "b1 b2"]);
  assert.deepEqual(rows(0, 4), ["", "b1 b2 b3 b4"]); // in front
  assert.deepEqual(rows(1, 4), ["a1", "b1 b2 b3"]);
  assert.deepEqual(rows(4, 0), ["a1 a2 a3 a4", ""]); // last
  assert.deepEqual(rows(1, 1), ["a1", "b1"]);
  assert.deepEqual(rows(0, 0), ["", ""]);
});

test("the race state: rules, clock and one line per rider", () => {
  assert.equal(parseRace([]), null);
  const race = parseRace([3, 3000, 40, 0, 12.5, 0, -1, 1, 4, 1, 250, 1, 100.5, 90, 2, 0, 1, 0, 200, 0, -1, -1, 0, 1]);
  assert.deepEqual(race, {
    laps: 3, lapLength: 3000, line: 40, countdown: 0, time: 12.5, over: false, endsIn: null, me: 1,
    lines: [
      { id: 4, bot: true, s: 250, laps: 1, finish: 100.5, bestLap: 90, unseats: 2, out: false },
      { id: 1, bot: false, s: 200, laps: 0, finish: null, bestLap: null, unseats: 0, out: true },
    ],
  });
});

test("race standings: the leader and the riders around you, always as many", () => {
  const lines = Array.from({ length: 12 }, (_, k) => ({ id: k + 1 }));
  const places = (id, each) => raceRows(lines, id, each).map((l) => l.place);
  assert.deepEqual(places(1, 2), [1, 2, 3, 4, 5]);
  assert.deepEqual(places(6, 2), [1, 4, 5, 6, 7, 8]);
  assert.deepEqual(places(12, 2), [1, 8, 9, 10, 11, 12]);
  assert.deepEqual(raceRows(lines.slice(0, 3), 2, 4).map((l) => l.id), [1, 2, 3]);
});
