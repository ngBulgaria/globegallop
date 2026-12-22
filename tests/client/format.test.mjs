import { test } from "node:test";
import assert from "node:assert/strict";
import {
  formatKm, lapText, ordinal, raceGap, raceLength, raceTime, roadDistance, shortName, timeAway, boardNumbers, waitingFor,
} from "../../client/js/format.js";

test("km show one decimal, rounded down, with thousands separators", () => {
  assert.equal(formatKm(0), "0.0");
  assert.equal(formatKm(-50), "0.0");
  assert.equal(formatKm(9999), "9.9"); // never a milestone early
  assert.equal(formatKm(10_000), "10.0");
  assert.equal(formatKm(1_234_567), "1,234.5");
});

test("road distances are metres under a km, else km with two decimals", () => {
  assert.equal(roadDistance(120.4), "120 m");
  assert.equal(roadDistance(-120.6), "121 m");
  assert.equal(roadDistance(1840), "1.84 km");
});

test("time away is seconds, then minutes and seconds", () => {
  assert.equal(timeAway(5.2), "5 s");
  assert.equal(timeAway(59.4), "59 s");
  assert.equal(timeAway(84), "1:24");
  assert.equal(timeAway(605), "10:05");
});

test("a leaderboard row: the sorted number, then the other two", () => {
  const row = { progress_m: 1234567, unseats: 1, falls: 2048 };
  assert.deepEqual(boardNumbers(row, "km"), { main: "1,234.5 km", rest: "1 knock-off · 2,048 falls" });
  assert.deepEqual(boardNumbers(row, "unseats"), { main: "1", rest: "1,234.5 km · 2,048 falls" });
  assert.deepEqual(boardNumbers(row, "falls"), { main: "2,048", rest: "1,234.5 km · 1 knock-off" });
});

test("long names are cut with an ellipsis, whole characters only", () => {
  assert.equal(shortName("Ada", 8), "Ada");
  assert.equal(shortName("Swift123", 8), "Swift123");
  assert.equal(shortName("Swift Lark", 8), "Swift L…");
  assert.equal(shortName("Wander Lark", 8), "Wander…"); // no space before the dots
  assert.equal(shortName("🐎🐎🐎🐎", 3), "🐎🐎…");
  assert.equal(shortName("Swift Lark", Infinity), "Swift Lark");
});

test("places, race times and laps", () => {
  assert.deepEqual([1, 2, 3, 4, 11, 12, 13, 21].map(ordinal), ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st"]);
  assert.equal(raceTime(403.219), "6:43.21");
  assert.equal(raceTime(59.999), "59.99"); // never "60.00"
  assert.equal(raceTime(60), "1:00.00");
  assert.equal(raceTime(125.06, 1), "2:05.0");
  assert.equal(raceTime(0.45), "0.45");
  assert.equal(lapText(0, 3), "Lap 1/3");
  assert.equal(lapText(3, 3), "Lap 3/3"); // finished
});

test("a race room: how long the race is, and whom it waits for", () => {
  assert.equal(raceLength(3, 3), "3 laps × 3 km = 9 km, about 6 min");
  assert.equal(raceLength(1, 12), "1 lap × 12 km = 12 km, about 8 min");
  assert.equal(waitingFor(["Ada"]), "Waiting for Ada");
  assert.equal(waitingFor(["A", "B", "C", "D"]), "Waiting for A, B, C, D");
  assert.equal(waitingFor(["A", "B", "C", "D", "E"]), "Waiting for A, B, C and 2 more");
});

test("a rider's gap to the first, their time once finished, or out", () => {
  const line = (id, s, finish = null, out = false) => ({ id, s, finish, out });
  const first = line(1, 5000);
  assert.equal(raceGap(first, first), "");
  assert.equal(raceGap(line(2, 4880), first), "+120 m");
  assert.equal(raceGap(line(3, 3160), first), "+1.84 km");
  assert.equal(raceGap(line(4, 6000, 403.21), first), "🏁 6:43.21");
  assert.equal(raceGap(line(5, 900, null, true), first), "out");
});
