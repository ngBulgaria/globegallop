// Joining while the server is swapped for a newer one (M39 A).
import { test } from "node:test";
import assert from "node:assert/strict";

const { AWAY_MS, RETRY_MS, UPDATING_MS, joinThroughUpdate } = await import(
  new URL("../../client/js/joining.js", import.meta.url));

const GAME = { game: {} };
const UPDATING = { updating: true };

/// Joins with a server giving these answers, the last one over and over.
async function join(answers, away = false) {
  let clock = 0;
  let asked = 0;
  let waits = 0;
  const joined = await joinThroughUpdate({
    connect: async () => answers[Math.min(asked++, answers.length - 1)],
    away: async () => away,
    waiting: () => waits++,
    sleep: async (ms) => void (clock += ms),
    now: () => clock,
  });
  return { joined, asked, waits, clock };
}

test("a server that is there answers at once", async () => {
  for (const answer of [GAME, { full: true }, { outdated: true }]) {
    assert.deepEqual(await join([answer]), { joined: answer, asked: 1, waits: 0, clock: 0 });
  }
});

test("keeps trying from the old server's answer, through nobody there, to the next server", async () => {
  const { joined, waits, clock } = await join([UPDATING, UPDATING, null, null, null, GAME]);
  assert.equal(joined, GAME);
  assert.equal(waits, 1);
  assert.equal(clock, 5 * RETRY_MS);
});

test("pressed when the old server is already gone", async () => {
  assert.equal((await join([null, null, GAME], true)).joined, GAME);
});

test("no connection at all: offline at once", async () => {
  assert.deepEqual(await join([null]), { joined: null, asked: 1, waits: 0, clock: 0 });
});

test("gives up in the end", async () => {
  assert.equal((await join([UPDATING])).clock, UPDATING_MS);
  const away = await join([null], true);
  assert.equal(away.joined, null);
  assert.equal(away.clock, AWAY_MS);
});

test("the next server's own answer ends the wait", async () => {
  const full = { full: true };
  assert.equal((await join([UPDATING, null, full])).joined, full);
});
