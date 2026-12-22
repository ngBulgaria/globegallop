// The broadcast (M30 E3): this page as airace.fun's Watch page shows it, in a
// frame, with ?tv#race=CODE. It joins that race's room as a watcher (the
// room page counts down to the start), then watches the race from three
// cameras up high or through the leader's eyes (render.js placeBroadcast,
// camera.js Director): Auto cuts between them, 1 2 3 4 hold one. No menus, no controls, no sound; game.css
// hides the rest (`html.tv`). When the room is gone it tells the page
// around it, which says when the next race is.

import { app, $, options } from "./app.js";
import { typing } from "./input.js";

/// Out of the room (room.js): tells the page around us (airace.fun's, the same
/// site) that the race is over, or that we lost it (`again`: worth another try).
export function tvEnded(again) {
  if (!options.tv) return;
  $("tv-over").hidden = false;
  if (window.parent !== window) window.parent.postMessage({ type: "tv-over", again }, location.origin);
}

function renderCams() {
  const now = app.renderer.cameraNow;
  for (const b of $("tv-cams").children) {
    const auto = b.dataset.cam === "auto";
    const on = now ? (auto ? now.auto : !now.auto && Number(b.dataset.cam) === now.index) : auto;
    b.setAttribute("aria-pressed", String(on));
  }
}

function pick(cam) {
  app.renderer.pickCamera(cam === "auto" ? null : Number(cam));
  renderCams();
}

export function setupTv() {
  if (!options.tv) return;
  document.documentElement.classList.add("tv");
  $("tv-cams").hidden = false;
  for (const b of $("tv-cams").children) b.addEventListener("click", () => pick(b.dataset.cam));
  addEventListener("keydown", (e) => {
    if (typing(e) || e.repeat) return;
    if (e.key === "0") pick("auto");
    else if (["1", "2", "3", "4"].includes(e.key)) pick(String(Number(e.key) - 1));
  });
  renderCams();
  // Scrolled out of sight on the page around us: nothing is drawn.
  new IntersectionObserver((seen) => {
    app.unseen = !seen.at(-1).isIntersecting;
  }).observe(document.documentElement);
  // Opened without a race, or moved to another page.
  const check = () => {
    if (!location.hash.startsWith("#race=")) tvEnded(false);
  };
  addEventListener("hashchange", check);
  addEventListener("popstate", check);
  check();
}
