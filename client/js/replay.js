// A past featured race watched again (M36 B), in airace.fun's frame:
// ?tv#replay=ID is the whole race, ?tv#highlights=ID its best moments cut
// together. The server sends what was written down of the race (its track, who
// rode, what people pressed) and this page rides it again (WASM
// `Game.replay`): first to its end, out of sight, to see that it ends as it
// did on the server, then to be watched. It can stand still, run faster and
// jump; the buttons for that are on the page around the frame (tv.js).

import { Game } from "../pkg/gallop_shared.js";
import { app, $ } from "./app.js";
import { clockTime } from "./format.js";
import { startRace } from "./lobby.js";
import { bestMoments, clipsOf, momentAt, momentText, sameEnd, startOf } from "./moments.js";
import { nameFor } from "./names.js";
import { resetRace } from "./race.js";
import { watchPick, watchRider } from "./watch.js";

const AHEAD_TICKS = 50; // ridden ahead in one go,
const AHEAD_MS = 25; // for this long before the page gets a turn

/// The replay the address asks for: ["#replay=12", "replay", "12"], or null.
export const replayAsked = () => /^#(replay|highlights)=(\d+)$/.exec(location.hash);

async function get(path, id) {
  const res = await fetch(`/featured/${path}?race=${id}`, { cache: "no-store" });
  if (!res.ok) throw new Error(`/featured/${path}: ${res.status}`);
  return res;
}

/// Gets the race, rides it to its end and shows it from its start. False: it
/// is gone, or it doesn't end as it did.
export async function openReplay() {
  const [, kind, id] = replayAsked();
  $("tv-over").textContent = "Getting the race ready…";
  $("tv-over").hidden = false;
  try {
    const [race, recording] = await Promise.all([
      get("replay", id).then((r) => r.json()),
      get("recording", id).then((r) => r.arrayBuffer()),
    ]);
    const game = Game.replay(new Uint8Array(recording));
    if (!game) throw new Error("not a recording");
    while (!rideAhead(game)) await new Promise((done) => setTimeout(done));
    if (!sameEnd(race, game.replay_result())) throw new Error("ridden again, the race ends otherwise");
    race.ids.forEach((rider, k) => game.set_replay_name(rider, race.lines[k].name ?? "A rider"));
    begin(game, kind, id, bestMoments(race.highlights ?? []));
  } catch (err) {
    console.warn(err);
    $("tv-over").textContent = "This race can't be shown again.";
    return false;
  }
  $("tv-over").hidden = true;
  return true;
}

/// A slice of the first ride through; true once it is over.
function rideAhead(game) {
  const until = performance.now() + AHEAD_MS;
  while (performance.now() < until) if (game.replay_ready(AHEAD_TICKS)) return true;
  return false;
}

function begin(game, kind, id, moments) {
  const nameOf = (rider) => game.rider_name(rider) ?? nameFor(rider);
  app.replay = {
    playing: true,
    speed: 1,
    ended: false,
    moments,
    texts: moments.map((m) => ({ at: clockTime(m.t), text: momentText(m, nameOf) })),
    clips: kind === "highlights" ? clipsOf(moments) : [], // none: the whole race
    clip: 0,
  };
  startRace(game, `replay/${id}`);
  if (app.replay.clips.length) playClip(0);
}

/// Jumps to `seconds` after GO, with whoever `moment` is about.
function goTo(seconds, moment) {
  app.replay.ended = false;
  app.game.replay_jump(seconds);
  app.renderer.cutAway();
  resetRace(); // the countdown and its sounds
  const rider = moment?.riders[0];
  if (rider === undefined) watchPick(0); // the leader
  else watchRider({ id: rider, name: app.game.rider_name(rider), bot: app.game.rider_is_bot(rider) });
}

function playClip(k) {
  const { clips, moments } = app.replay;
  app.replay.clip = k;
  goTo(clips[k].from, moments[clips[k].moment]);
}

/// How many times as fast as it was the race goes on now (loop.js); 0: it
/// stands still, also until the picture of a place it jumped to is there.
export function replaySpeed() {
  const { playing, speed } = app.replay;
  return playing && !app.renderer.covered ? speed : 0;
}

/// Every frame: on to the next clip, or the end.
export function replayFrame() {
  const r = app.replay;
  if (!r.playing) return;
  const [time, length] = app.game.replay_times();
  if (time < Math.min(length, r.clips[r.clip]?.to ?? length)) return;
  if (r.clip + 1 < r.clips.length) return playClip(r.clip + 1);
  r.ended = true;
  r.playing = false;
}

// ---- The buttons on the page around us -------------------------------------------

export function playReplay(playing) {
  const r = app.replay;
  if (!r) return;
  r.playing = playing;
  if (!playing || !r.ended) return;
  if (r.clips.length) playClip(0);
  else goTo(-Infinity);
}

export function setReplaySpeed(speed) {
  if (app.replay && [1, 2, 4].includes(speed)) app.replay.speed = speed;
}

/// To moment `k`, and on from there.
export function showMoment(k) {
  const r = app.replay;
  const moment = r?.moments[k];
  if (!moment) return;
  r.playing = true;
  r.clip = Math.max(0, r.clips.findLastIndex((c) => c.moment <= k));
  goTo(startOf(moment), moment);
}

/// How the replay stands, for those buttons; null: no replay.
export function replayState() {
  const r = app.replay;
  if (!r) return null;
  const [time, length] = app.game.replay_times();
  return {
    playing: r.playing,
    speed: r.speed,
    time: `${clockTime(Math.max(0, time))} / ${clockTime(length)}`,
    moments: r.texts,
    moment: momentAt(r.moments, time),
  };
}
