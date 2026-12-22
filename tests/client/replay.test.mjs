// A recorded race ridden again as the browser does it: the WASM build
// (client/pkg, made by check.sh before these tests) and the recording and result
// the server's build pinned (shared/src/golden.rs).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const client = new URL("../../client/", import.meta.url);
const { initSync, Game } = await import(new URL("pkg/gallop_shared.js", client));
const { sameEnd } = await import(new URL("js/moments.js", client));
const { parseRace } = await import(new URL("js/parse.js", client));
initSync({ module: readFileSync(new URL("pkg/gallop_shared_bg.wasm", client)) });
const recording = readFileSync(new URL("featured.rec", import.meta.url));
const race = JSON.parse(readFileSync(new URL("featured.json", import.meta.url), "utf8"));

function open() {
  const game = Game.replay(recording);
  while (!game.replay_ready(500));
  return game;
}

test("the browser rides a recorded race to the end the server saw, to the last bit", () => {
  const game = open();
  const end = [...game.replay_result()];
  assert.ok(sameEnd(race, end));
  assert.deepEqual(end.filter((_, k) => k % 2), race.lines.map((l) => (l.finish === null ? -1 : Math.fround(l.finish))));
  assert.equal(Game.replay(new Uint8Array([1, 2, 3])), undefined, "not a recording");
});

test("it is watched from the grid to the end, then stands still", () => {
  const game = open();
  const [from, length] = game.replay_times();
  assert.equal(from, -5);
  assert.ok(game.watching && !game.is_online);
  for (let k = 0; k < 20 * 65; k++) game.step(0, 0, 0);
  assert.equal(game.replay_times()[0], 60);
  assert.equal(parseRace(game.race_state()).time.toFixed(1), "60.0");
  while (!parseRace(game.race_state()).over) game.step(0, 0, 0);
  for (let k = 0; k < 40; k++) game.step(0, 0, 0);
  assert.deepEqual([...game.replay_times()], [length, length]);
  assert.deepEqual(parseRace(game.race_state()).lines.map((l) => l.id), race.ids);
});

test("jumping about shows the same moment as riding there, following the leader", () => {
  const straight = open();
  for (let k = 0; k < 20 * 45; k++) straight.step(0, 0, 0);
  const game = open();
  game.watch_rider(race.ids[4]);
  game.replay_jump(1e9);
  game.replay_jump(40);
  assert.deepEqual(game.race_state(), straight.race_state());
  assert.equal(game.player_id, parseRace(game.race_state()).lines[0].id);
  assert.equal(game.take_events().length, 0);
  game.replay_jump(-Infinity);
  assert.equal(game.replay_times()[0], -5);
  assert.equal(parseRace(game.race_state()).countdown, 5);
});

test("names come from the page; who is a horse from the recording", () => {
  const game = open();
  game.set_replay_name(race.ids[0], "Ironhoof");
  assert.equal(game.rider_name(race.ids[0]), "Ironhoof");
  assert.equal(game.rider_name(race.ids[1]), undefined);
  const people = parseRace(game.race_state()).lines.filter((l) => !l.bot).map((l) => l.id);
  assert.deepEqual(people.sort((a, b) => a - b), [7, 9, 21]);
  for (const id of race.ids) assert.equal(game.rider_is_bot(id), !people.includes(id));
});
