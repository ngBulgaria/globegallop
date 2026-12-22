// The Watch page of airace.fun (M32 D): the race on now in a frame, the
// game's own page with ?tv (js/tv.js), from when its room opens (10 minutes
// before the start) until it closes. It is loaded only while this page is
// open: the front page's Watch button leads here.

import { pageOf } from "/airace/pages.js";

const $ = (id) => document.getElementById(id);

let live = null; // the race on now, from the schedule: { code, race, racing, ... }
let shown = null; // the room in the frame
let over = null; // the room the frame said is over (the schedule may still name it a moment)
let reload = () => {};

/// The schedule as just fetched (airace.js; null: no server); `again`
/// fetches it anew.
export function watchSchedule(schedule, again) {
  live = schedule?.live ?? null;
  reload = again;
  // Without an answer from the server the race in the frame goes on.
  if (schedule) render();
}

function render() {
  const open = pageOf(location.hash).page === "watch";
  const code = open && live && live.code !== over ? live.code : null;
  $("watch-none").hidden = Boolean(code);
  $("watch-full").hidden = !code || !$("tv-box").requestFullscreen;
  $("watch-game").hidden = !code;
  if (code) $("watch-game").href = `/index.html#race=${code}`;
  if (code === shown) return;
  shown = code;
  $("tv-box").hidden = !code;
  // A new address loads the page afresh (a different hash alone wouldn't).
  $("tv").src = code ? `/index.html?tv=${Date.now()}#race=${code}` : "about:blank";
}

addEventListener("message", (e) => {
  if (e.origin !== location.origin || e.source !== $("tv").contentWindow) return;
  if (e.data?.type !== "tv-over" || !shown) return;
  // Lost, not over: the next refresh opens it again.
  if (!e.data.again) over = shown;
  live = null;
  if (document.fullscreenElement) document.exitFullscreen();
  render();
  if (!e.data.again) reload(); // the next race
});
$("watch-full").addEventListener("click", () => $("tv-box").requestFullscreen());
addEventListener("hashchange", render);
