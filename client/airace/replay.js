// A past race on the Watch page (M36 B): #highlights=12 is its best moments cut
// together, #replay=12 the whole race. The frame rides it again (js/replay.js)
// and says how it stands with everything else (watch.js, `replay` in
// `tv-race`); the buttons here say what to do: `tv-play`, `tv-speed`,
// `tv-moment`. When it can't be watched any more, its result is shown instead.

import { api } from "/js/account.js";
import { raceItem, raceTitle } from "/airace/past.js";

const $ = (id) => document.getElementById(id);
const OTHER = { replay: "highlights", highlights: "replay" };
const NAMES = { replay: "Full race", highlights: "Highlights" };

let past = null; // the race asked for: { id, race (null: not here yet), note (why it isn't watched) }
let moments = ""; // whose buttons are on the page

/// The past race `id` (null: none), asked for once; `render` when it is here.
/// True: it can be watched.
export function pastRace(id, render) {
  if (id !== (past?.id ?? null)) {
    past = id && { id, race: null, note: "" };
    if (past) ask(past, render);
  }
  return Boolean(past?.race && !past.note);
}

async function ask(mine, render) {
  const r = await api("GET", `/featured/replay?race=${mine.id}`);
  if (past !== mine) return;
  if (r.ok) mine.race = r.data;
  if (r.status === 404) mine.note = "There is no such race.";
  else if (!r.ok) mine.note = "Can't get this race right now.";
  else if (!r.data.replay) mine.note = "Races can be watched again for about a day, this one no longer. How it ended:";
  render();
}

/// The frame couldn't show it after all.
export function pastFailed() {
  if (past) past.note = "This race can't be shown again. How it ended:";
}

/// What the page says around the frame: which race, the way to its other
/// replay, or why there is none and how it ended. `kind` null: no past race.
export function showPast(kind) {
  const race = past?.race;
  $("watch-back").href = kind ? "#past" : "#next";
  $("watch-now").hidden = Boolean(kind);
  $("watch-past").hidden = !race;
  $("watch-past").textContent = race && kind ? `${NAMES[kind]} · ${raceTitle(race)}` : "";
  $("watch-gone").hidden = !past?.note;
  $("watch-gone").textContent = past?.note ?? "";
  $("watch-result").hidden = !past?.note || !race;
  $("watch-result").replaceChildren(...(race && past.note ? [raceItem({ ...race, replay: false }, true)] : []));
  const watched = race && !past.note && kind;
  $("watch-other").hidden = $("watch-share").hidden = !watched;
  if (!watched) return;
  $("watch-other").href = `#${OTHER[kind]}=${past.id}`;
  $("watch-other").textContent = NAMES[OTHER[kind]];
}

/// How the replay in the frame stands (null: the race on now). `tell`: to the frame.
export function showReplay(replay, tell) {
  $("tv-replay").hidden = !replay;
  if (!replay) return;
  $("tv-play").textContent = replay.playing ? "❚❚" : "▶";
  $("tv-play").setAttribute("aria-label", replay.playing ? "Pause" : "Play");
  $("tv-play").onclick = () => tell({ type: "tv-play", playing: !replay.playing });
  $("tv-time").textContent = replay.time;
  for (const b of $("tv-speeds").children) {
    b.setAttribute("aria-pressed", String(Number(b.dataset.speed) === replay.speed));
    b.onclick = () => tell({ type: "tv-speed", speed: Number(b.dataset.speed) });
  }
  // Made once for a race: a button being tapped stays.
  const key = JSON.stringify(replay.moments);
  if (key !== moments) {
    moments = key;
    $("tv-moments").replaceChildren(...replay.moments.map((m, k) => {
      const b = document.createElement("button");
      b.type = "button";
      const at = document.createElement("small");
      at.textContent = m.at;
      b.append(at, m.text);
      b.addEventListener("click", () => tell({ type: "tv-moment", moment: k }));
      return b;
    }));
  }
  [...$("tv-moments").children].forEach((b, k) => b.setAttribute("aria-pressed", String(k === replay.moment)));
}

$("watch-share").addEventListener("click", async () => {
  const button = $("watch-share");
  const url = location.href;
  if (matchMedia("(pointer: coarse)").matches && navigator.share) {
    navigator.share({ title: document.title, url }).catch(() => {}); // closed again
    return;
  }
  try {
    await navigator.clipboard.writeText(url);
    button.textContent = "Link copied";
  } catch {
    button.textContent = "Copy the address"; // the address bar has the same link
  }
  setTimeout(() => (button.textContent = "Share link"), 2000);
});
