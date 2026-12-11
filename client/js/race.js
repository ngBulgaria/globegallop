// Racing (M19): the countdown, the HUD's place, lap and time, laps and the
// finish as banners, and the results. The race itself runs in the WASM Game;
// `app.race` is its state, read once a frame (parse.js `parseRace`; null on
// the endless road). Online the race comes from a room (room.js), offline
// from `?race=3x3` (laps × km).

import { app, $ } from "./app.js";
import { lapText, ordinal, raceTime } from "./format.js";
import { parseRace } from "./parse.js";
import { resetRide, riderName, saveBest, setText, showFlash } from "./hud.js";
import { resetClock } from "./loop.js";
import { leaveGame } from "./quit.js";
import { backToRoom, inRoom } from "./room.js";
import { useOfflineGame } from "./world.js";

const GO_MS = 900; // "GO!" stays this long
const RESULTS_AFTER_MS = 5000; // after your finish, as long as your horse rides on

let laps = 0; // your laps at the last look
let waiting = false; // it was before GO at the last look
let counted = 0; // the last number counted down out loud
let goUntil = 0;
let finishedAt = 0; // performance.now() when you finished
let shown = null; // results opened by themselves: null, "mine" (you finished), "over"
let rowsAt = 0;

/// Before a race: nothing seen yet.
export function resetRace() {
  laps = 0;
  waiting = false;
  counted = 0;
  goUntil = 0;
  finishedAt = 0;
  shown = null;
  $("results").hidden = true;
}

/// Your line in the table, with your place (1 = first), or null.
function mine(race) {
  const k = race.lines.findIndex((l) => l.id === race.me);
  return k < 0 ? null : { ...race.lines[k], place: k + 1 };
}

/// Every frame, first thing in the HUD: reads the race and shows what changed.
export function updateRace(now) {
  const race = app.started ? parseRace(app.game.race_state()) : null;
  app.race = race;
  document.body.classList.toggle("racing", !!race);
  $("race-hud").hidden = !race;
  $("countdown").hidden = !race;
  if (!race) return;
  showCountdown(race, now);
  announce(race, now);
  // Once you finished and your horse is gone, you watch the others.
  if (app.game.watching && !app.watchMode) watchOthers();
  showPlace(race);
  openResults(race, now);
  if (!$("results").hidden && now - rowsAt > 250) showResults(race, now);
}

/// "3 · 2 · 1 · GO!" in the middle.
function showCountdown(race, now) {
  if (race.countdown > 0) {
    waiting = true;
    const number = Math.ceil(race.countdown);
    setText($("countdown"), number > 3 ? "Get ready" : number);
    if (number <= 3 && number !== counted) app.sound.play("count");
    counted = number;
    return;
  }
  if (waiting) {
    waiting = false;
    goUntil = now + GO_MS;
    app.sound.play("go");
  }
  if (now < goUntil) setText($("countdown"), "GO!");
  else $("countdown").hidden = true;
}

/// Banners for your laps and your finish.
function announce(race, now) {
  const me = mine(race);
  if (!me) return;
  if (me.finish !== null && !finishedAt) {
    finishedAt = now;
    saveBest(); // the km, while the game still has your rider
    showFlash(`🏁 ${ordinal(me.place)}! ${raceTime(me.finish)}`, RESULTS_AFTER_MS / 1000);
    app.sound.play(me.place === 1 ? "win" : "finish");
  } else if (me.laps > laps && me.finish === null) {
    const last = me.laps + 1 === race.laps;
    showFlash(last ? "Last lap!" : lapText(me.laps, race.laps), 2);
    app.sound.play(last ? "lastLap" : "lap");
  }
  laps = me.laps;
}

function watchOthers() {
  app.watchMode = true;
  app.watchAuto = true;
  app.following = null;
  app.input.releaseAll();
  $("touch").hidden = true;
  $("watchbar").hidden = false;
  $("watch-find").hidden = true;
}

/// Place, lap and time of the rider on screen (you, or whom you watch).
function showPlace(race) {
  const k = race.lines.findIndex((l) => l.id === app.game.player_id);
  const line = race.lines[k];
  if (!line) return;
  setText($("race-place"), ordinal(k + 1));
  setText($("race-of"), `of ${race.lines.length}`);
  setText($("race-lap"), lapText(line.laps, race.laps));
  setText($("race-time"), raceTime(line.finish ?? race.time, 1));
}

// ---- Results -------------------------------------------------------------------

/// Opens the results by themselves twice: once you finished (and rode out),
/// and when the race is over.
function openResults(race, now) {
  const rodeOut = finishedAt > 0 && now - finishedAt >= RESULTS_AFTER_MS;
  if (race.over && shown !== "over" && (rodeOut || !finishedAt)) {
    shown = "over";
  } else if (rodeOut && !shown) {
    shown = "mine";
  } else {
    return;
  }
  $("results").hidden = false;
  rowsAt = 0;
}

function showResults(race, now) {
  rowsAt = now;
  const me = mine(race);
  setText($("results-title"), me?.finish != null ? `You finished ${ordinal(me.place)}` : "Race over");
  setText($("results-note"), race.over ? "" : race.endsIn === null ? "Others are still riding."
    : `Others are still riding: ${Math.ceil(race.endsIn)} s left.`);
  $("results-watch").hidden = race.over;
  setText($("results-again"), inRoom() ? "Back to the room" : "Race again");
  const winner = race.lines[0].finish;
  $("results-rows").replaceChildren(...race.lines.map((l, k) => resultRow(l, k, race, winner)));
}

/// Place, name, time (the winner's, else how far behind), best lap, riders
/// knocked off.
function resultRow(l, k, race, winner) {
  const row = document.createElement("tr");
  if (l.id === race.me) row.className = "me";
  const cell = (content) => row.insertCell().append(content);
  cell(String(k + 1));
  cell(riderName(l.id));
  let time = race.over || l.out ? "not finished" : "riding…";
  if (l.finish !== null) time = k === 0 ? raceTime(l.finish) : `+${raceTime(l.finish - winner)}`;
  cell(time);
  cell(l.bestLap === null ? "—" : raceTime(l.bestLap));
  cell(String(l.unseats));
  return row;
}

/// Another race: from the room you came from, or offline on a new track.
function raceAgain() {
  if (inRoom()) return backToRoom();
  app.watchMode = false;
  app.following = null;
  useOfflineGame();
  resetRide();
  resetRace();
  $("feed").replaceChildren();
  $("touch").hidden = false;
  $("watchbar").hidden = true;
  app.rideStartedAt = performance.now();
  resetClock();
}

export function setupRace() {
  $("results-again").addEventListener("click", raceAgain);
  $("results-watch").addEventListener("click", () => ($("results").hidden = true));
  $("results-menu").addEventListener("click", leaveGame);
}
