// The Watch page of airace.fun (M32 D): the race on now in a frame, the
// game's own page with ?tv (js/tv.js), from when its room opens (10 minutes
// before the start) until it closes. It is loaded only while this page is
// open: the front page's Watch button leads here. The picture is the race
// alone; the cameras, whom to follow and the race order are here, under it:
// the frame says how the race stands 4 times a second (`tv-race`) and does
// what is picked (`tv-camera`, `tv-follow`). A past race is watched here too
// (replay.js).

import { besideRider } from "/airace/lineup.js";
import { pageOf } from "/airace/pages.js";
import { pastFailed, pastRace, showPast, showReplay } from "/airace/replay.js";

const $ = (id) => document.getElementById(id);

let live = null; // the race on now, from the schedule: { code, race, racing, ... }
let shown = null; // what is in the frame: "race=K7QM", "replay=12", "highlights=12"
let over = null; // the room the frame said is over (the schedule may still name it a moment)
let reload = () => {};
let race = null; // how the race in the frame stands, as it last said
const rows = new Map(); // rider id -> their row in the race order

/// The schedule as just fetched (airace.js; null: no server); `again`
/// fetches it anew.
export function watchSchedule(schedule, again) {
  live = schedule?.live ?? null;
  reload = again;
  // Without an answer from the server the race in the frame goes on.
  if (schedule) render();
}

function render() {
  const { page, kind = null, value } = pageOf(location.hash);
  const past = page === "watch" ? kind : null;
  const watchable = pastRace(past && value, render);
  let wanted = null;
  if (past) wanted = watchable ? `${past}=${value}` : null;
  else if (page === "watch" && live && live.code !== over) wanted = `race=${live.code}`;
  showPast(past);
  $("watch-none").hidden = Boolean(wanted || past);
  $("watch-full").hidden = !wanted || !$("watch-live").requestFullscreen;
  $("watch-game").hidden = !wanted || Boolean(past);
  // The game's own site, as Race yourself knows it (airace-account.js).
  if (wanted) $("watch-game").href = `${new URL(document.querySelector("[data-race-yourself]").href).origin}/#${wanted}`;
  if (wanted === shown) return;
  shown = wanted;
  $("watch-live").hidden = !wanted;
  showRace(null); // until the frame says how it stands
  // A new address loads the page afresh (a different hash alone wouldn't).
  $("tv").src = wanted ? `/index.html?tv=${Date.now()}#${wanted}` : "about:blank";
}

/// Tells the frame what was picked.
function ask(message) {
  $("tv").contentWindow?.postMessage(message, location.origin);
}
const follow = (id) => ask({ type: "tv-follow", id });

/// The cameras, who is followed and the race order, as the frame said
/// (tv.js tellRace; null: nothing yet).
function showRace(said) {
  race = said;
  $("tv-bar").hidden = $("tv-riders").hidden = !race;
  showReplay(race?.replay ?? null, ask);
  if (!race) {
    rows.clear();
    return $("tv-riders").replaceChildren();
  }
  for (const b of $("tv-cameras").children) b.setAttribute("aria-pressed", String(b.dataset.camera === String(race.camera)));
  const k = race.riders.findIndex((r) => r.id === race.following);
  setText($("tv-name"), k < 0 ? "–" : `${k + 1}. ${race.riders[k].name}`);
  setText($("tv-lap"), [race.lap, race.time].filter(Boolean).join(" · "));
  $("tv-leader").setAttribute("aria-pressed", String(race.leader));
  race.riders.forEach((r, place) => riderRow(r).show(r, place));
}

function setText(el, text) {
  if (el.textContent !== text) el.textContent = text;
}

/// A rider's row, made once: it moves up and down the list (CSS `order`), so
/// a tap never lands on whoever just took that place.
function riderRow({ id }) {
  if (rows.has(id)) return rows.get(id);
  const li = document.createElement("li");
  const b = document.createElement("button");
  b.type = "button";
  const [place, name, gap] = ["span", "b", "small"].map((tag) => b.appendChild(document.createElement(tag)));
  b.addEventListener("click", () => follow(id));
  li.append(b);
  $("tv-riders").append(li);
  const row = {
    show(r, k) {
      li.style.order = k;
      b.style.setProperty("--shirt", r.shirt);
      b.disabled = !r.riding;
      b.setAttribute("aria-pressed", String(r.id === race.following));
      setText(place, `${k + 1}.`);
      setText(name, r.person ? `🏇 ${r.name}` : r.name);
      setText(gap, r.gap);
    },
  };
  rows.set(id, row);
  return row;
}

for (const b of $("tv-cameras").children) {
  b.addEventListener("click", () => ask({ type: "tv-camera", camera: b.dataset.camera }));
}
for (const [id, step] of [["tv-ahead", -1], ["tv-behind", 1]]) {
  $(id).addEventListener("click", () => {
    const other = race && besideRider(race.riders, race.following, step);
    if (other !== null) follow(other);
  });
}
$("tv-leader").addEventListener("click", () => follow(null));

addEventListener("message", (e) => {
  if (e.origin !== location.origin || e.source !== $("tv").contentWindow) return;
  if (e.data?.type === "tv-race" && shown) return showRace(e.data);
  if (e.data?.type === "tv-gone" && shown) {
    pastFailed();
    return render();
  }
  if (e.data?.type !== "tv-over" || !shown) return;
  // Lost, not over: the next refresh opens it again.
  if (!e.data.again) over = shown.replace("race=", "");
  live = null;
  if (document.fullscreenElement) document.exitFullscreen();
  render();
  if (!e.data.again) reload(); // the next race
});
$("watch-full").addEventListener("click", () => $("watch-live").requestFullscreen());
addEventListener("hashchange", render);
