// The broadcast (M30 E3): this page as airace.fun's Watch page shows it, in a
// frame, with ?tv#race=CODE. It joins that race's room as a watcher (the
// room page counts down to the start), then watches the race from three
// cameras up high or through the leader's eyes (cameras.js placeBroadcast,
// camera.js Director). The picture holds the race and the names over the
// horses, nothing else (game.css hides the rest, `html.tv`): the cameras,
// whom to follow and the list of riders are on the page around it
// (client/airace/watch.js), which is told how the race stands and says what
// was picked. When the room is gone it hears that too. A past race is
// watched the same way, with #replay=ID or #highlights=ID (replay.js).

import { app, $, options } from "./app.js";
import { lapText, raceGap, timeAway } from "./format.js";
import { typing } from "./input.js";
import { lookFor } from "./models.js";
import { nameFor } from "./names.js";
import { parseRace } from "./parse.js";
import { openReplay, playReplay, replayAsked, replayState, setReplaySpeed, showMoment } from "./replay.js";
import { watchPick, watchRider } from "./watch.js";

const TELL_MS = 250;

/// Tells the page around us (airace.fun's, the same site), if there is one.
function tell(message) {
  if (window.parent !== window) window.parent.postMessage(message, location.origin);
}

/// Out of the room (room.js): tells the page around us (airace.fun's, the same
/// site) that the race is over, or that we lost it (`again`: worth another try).
export function tvEnded(again) {
  if (!options.tv) return;
  $("tv-over").hidden = false;
  tell({ type: "tv-over", again });
}

/// A rider's name as over their horse (hud.js displayName, without the ™).
const nameOf = (id) => app.game.rider_name(id) ?? nameFor(id);

/// How the race stands: the lap and time of whoever is followed, the camera,
/// and everyone in race order.
function tellRace() {
  const { game, renderer } = app;
  const race = app.started ? parseRace(game.race_state()) : null;
  if (!race) return;
  const following = race.lines.find((l) => l.id === game.player_id);
  const camera = renderer.cameras.cameraNow;
  tell({
    type: "tv-race",
    lap: lapText(following?.laps ?? 0, race.laps),
    time: race.countdown > 0 ? "" : timeAway(race.time),
    camera: camera && !camera.auto ? camera.index : "auto",
    following: following?.id ?? null,
    leader: app.watchAuto, // whoever leads, not one rider picked
    riders: race.lines.map((l) => ({
      id: l.id,
      name: nameOf(l.id),
      person: !l.bot,
      shirt: lookFor(l.id, false, l.bot).shirt,
      gap: raceGap(l, race.lines[0]),
      riding: l.finish === null && !l.out,
    })),
    replay: replayState(),
  });
}

/// A camera: "auto", or its number (SHOTS in camera.js).
function pickCamera(camera) {
  app.renderer.cameras.pickCamera(camera === "auto" ? null : Number(camera));
  tellRace();
}

/// What was picked on the page around us.
function heard(e) {
  if (e.origin !== location.origin || e.source !== window.parent) return;
  const { type, camera, id, playing, speed, moment } = e.data ?? {};
  if (type === "tv-camera") pickCamera(camera);
  else if (type === "tv-follow" && id === null) watchPick(0); // the leader
  else if (type === "tv-follow") {
    watchRider({ id, name: nameOf(id), bot: app.game.rider_is_bot(id) });
  } else if (type === "tv-play") playReplay(playing);
  else if (type === "tv-speed") setReplaySpeed(speed);
  else if (type === "tv-moment") showMoment(moment);
}

export function setupTv() {
  if (!options.tv) return;
  document.documentElement.classList.add("tv");
  addEventListener("message", heard);
  // Not in the loop: that stands still while the picture is out of sight.
  setInterval(tellRace, TELL_MS);
  addEventListener("keydown", (e) => {
    if (typing(e) || e.repeat) return;
    if (e.key === "0") pickCamera("auto");
    else if (["1", "2", "3", "4"].includes(e.key)) pickCamera(Number(e.key) - 1);
  });
  // Scrolled out of sight on the page around us: nothing is drawn.
  new IntersectionObserver((seen) => {
    app.unseen = !seen.at(-1).isIntersecting;
  }).observe(document.documentElement);
  if (replayAsked()) {
    openReplay().then((shown) => shown || tell({ type: "tv-gone" }));
    return;
  }
  // Opened without a race, or moved to another page.
  const check = () => {
    if (!location.hash.startsWith("#race=")) tvEnded(false);
  };
  addEventListener("hashchange", check);
  addEventListener("popstate", check);
  check();
}
