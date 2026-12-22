// A past race's highlights: which moments, how they are cut (client/js/moments.js).
import { test } from "node:test";
import assert from "node:assert/strict";

const { bestMoments, clipsOf, momentAt, momentText, sameEnd, startOf } = await import(new URL("../../client/js/moments.js", import.meta.url));

const start = { t: 0, kind: "start", riders: [] };
const finish = { t: 400, kind: "finish", riders: [3] };
const off = (t) => ({ t, kind: "knock_off", riders: [1, 2] });
const lead = (t) => ({ t, kind: "lead", riders: [2, 1] });

test("a quiet race shows all its moments, in order", () => {
  assert.deepEqual(bestMoments([start, off(50), lead(90), finish]), [start, off(50), lead(90), finish]);
  assert.deepEqual(bestMoments([start]), [start], "nobody finished");
  assert.deepEqual(bestMoments([]), []);
  assert.deepEqual(bestMoments([start, { t: 9, kind: "dance", riders: [] }]), [start], "a kind we don't know");
});

test("a wild race shows about a minute: start, finish, knock-offs and leads in turn, the latest", () => {
  const many = Array.from({ length: 15 }, (_, k) => [off(20 + k * 25), lead(30 + k * 25)]).flat();
  const best = bestMoments([start, ...many, finish]);
  assert.deepEqual(best, [start, off(320), off(345), lead(355), off(370), lead(380), finish]);
  const length = clipsOf(best).reduce((sum, c) => sum + c.to - c.from, 0);
  assert.ok(length > 45 && length <= 60, `${length} s`);
});

test("moments close together are one clip, each clip knows its first moment", () => {
  const clips = clipsOf([start, off(5), off(50), lead(56), off(100), finish]);
  assert.deepEqual(clips, [
    { from: -3, to: 8, moment: 0 },
    { from: 46, to: 60, moment: 2 },
    { from: 96, to: 103, moment: 4 },
    { from: 394, to: 404, moment: 5 },
  ]);
  for (let i = 1; i < clips.length; i++) assert.ok(clips[i].from > clips[i - 1].to);
});

test("which moment is on", () => {
  const moments = [start, off(50), lead(52), finish];
  assert.equal(momentAt(moments, -5), -1);
  assert.equal(momentAt(moments, startOf(start)), 0);
  assert.equal(momentAt(moments, 48), 1);
  assert.equal(momentAt(moments, 51), 2, "the later one");
  assert.equal(momentAt(moments, 200), -1);
  assert.equal(momentAt(moments, 404), 3);
});

test("a moment in words", () => {
  const nameOf = (id) => ["", "Ada", "Bo", "Cy"][id];
  assert.equal(momentText(start, nameOf), "The start");
  assert.equal(momentText(off(5), nameOf), "Ada knocks Bo off");
  assert.equal(momentText(lead(5), nameOf), "Bo takes the lead");
  assert.equal(momentText(finish, nameOf), "The finish");
});

test("a race ends the same only with the same places and times", () => {
  const race = { ids: [4, 2, 9], lines: [{ finish: 361.25 }, { finish: 370.1 }, { finish: null }] };
  const end = [4, 361.25, 2, Math.fround(370.1), 9, -1];
  assert.ok(sameEnd(race, end));
  assert.ok(!sameEnd(race, [2, 361.25, 4, 370.1, 9, -1]), "other places");
  assert.ok(!sameEnd(race, [4, 361.3, 2, 370.1, 9, -1]), "another time");
  assert.ok(!sameEnd(race, [4, 361.25, 2, 370.1, 9, 400]), "one more finished");
  assert.ok(!sameEnd(race, end.slice(0, 4)));
  assert.ok(!sameEnd({ ids: [], lines: [] }, []), "nothing known");
});
