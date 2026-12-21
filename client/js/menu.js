// The main menu's pages: home (Endless, Race, Featured, Spectate, Leaderboard, ...) and
// the pages behind it, shown one at a time in the menu card. Each has its own
// address (#about), so the phone's back button works. Some pages are plain
// text in index.html, some ask the server when opened: the profile
// (lobby.js), who is riding now (watch.js), the races (room.js; a race room
// is #race=K7QM), the featured races (featured.js), the leaderboard (leaderboard.js),
// the world's numbers (here).

import { app, $, options, coarsePointer } from "./app.js";
import { formatKm } from "./format.js";
import { refreshFeatured } from "./featured.js";
import { refreshLeaderboard, setupLeaderboard } from "./leaderboard.js";
import { refreshProfile, start } from "./lobby.js";
import { leaveRoom, refreshRaces, refreshRoom } from "./room.js";
import { refreshSpectate } from "./watch.js";

const PAGES = ["home", "race", "featured", "room", "profile", "spectate", "leaderboard", "howto", "about"];
/// What a page gets from the server each time it opens.
const REFRESH = {
  race: () => refreshRaces(),
  featured: () => refreshFeatured(),
  room: () => refreshRoom(),
  profile: () => refreshProfile(),
  spectate: () => refreshSpectate(),
  leaderboard: () => refreshLeaderboard(),
  about: () => refreshAbout(),
};
const EARTH_M = 40_075_000; // once around the globe, at the equator

let page = "home";

function show(id) {
  page = id;
  if (id !== "room") leaveRoom();
  for (const p of PAGES) $(`page-${p}`).hidden = p !== id;
  $("start").scrollTop = 0;
  $("menu-card").scrollTop = 0;
  if (!coarsePointer.matches) focusable()[0]?.focus({ preventScroll: true });
  REFRESH[id]?.();
}

export const pageOpen = (id) => page === id;

/// Opens a page over the current one (`address`: if not just its name).
export function openPage(id, address = id) {
  if (id === page) return;
  history.pushState({ menu: true }, "", `#${address}`);
  show(id);
}

/// The open page is no use any more: back to `id`, the one it came from.
export function closePage(id) {
  if (history.state?.menu) {
    history.back();
  } else {
    history.replaceState(null, "", `#${id}`);
    show(id);
  }
}

/// One page back; to home if this page was opened by its address.
function back() {
  if (history.state?.menu) history.back();
  else goHome();
}

/// The home page, whatever was open.
export function goHome() {
  history.replaceState(null, "", location.pathname + location.search);
  show("home");
}

function showFromAddress() {
  const id = location.hash.startsWith("#race=") ? "room" : location.hash.slice(1);
  show(PAGES.includes(id) ? id : "home");
}

/// What the keyboard can reach on the page, top to bottom.
function focusable() {
  return [...$(`page-${page}`).querySelectorAll("button, input, select, a")].filter((el) => !el.disabled && el.offsetParent);
}

/// ↑ ↓ walk through the buttons (in a list they pick), Enter plays, Esc goes back.
function menuKey(e) {
  if (app.started || app.starting || app.settings.isOpen) return;
  if (e.code === "Escape") {
    if (page !== "home") back();
  } else if ((e.code === "ArrowDown" || e.code === "ArrowUp") && e.target.tagName !== "SELECT") {
    e.preventDefault();
    const items = focusable();
    const at = items.indexOf(document.activeElement);
    const step = e.code === "ArrowDown" ? 1 : -1;
    const next = at < 0 ? 0 : (at + step + items.length) % items.length;
    items[next]?.focus();
  } else if (e.key === "Enter" && !e.repeat && page === "home" && e.target === document.body) {
    start();
  }
}

/// The world so far, over everyone signed up (the server's database), and the
/// version the server runs (the commit it was built from).
async function refreshAbout() {
  let totals = null;
  let version = null;
  if (!options.forceOffline) {
    const get = async (path) => {
      try {
        const res = await fetch(path, { cache: "no-store" });
        return res.ok ? await res.json() : null;
      } catch {
        return null;
      }
    };
    [totals, version] = await Promise.all([get("totals"), get("healthz").then((h) => h?.version)]);
  }
  $("about-version").hidden = !version;
  if (version) $("about-version").textContent = `Version ${version.slice(0, 12)}`;
  $("about-totals").hidden = !totals;
  if (!totals) return;
  $("total-riders").textContent = totals.riders.toLocaleString("en");
  $("total-km").textContent = formatKm(totals.progress_m);
  $("total-laps").textContent = (totals.progress_m / EARTH_M).toFixed(2);
}

export function setupMenu() {
  for (const button of document.querySelectorAll("[data-page]")) {
    button.addEventListener("click", () => openPage(button.dataset.page));
  }
  for (const button of document.querySelectorAll(".page-back")) button.addEventListener("click", back);
  setupLeaderboard();
  addEventListener("popstate", () => {
    if (!app.started) showFromAddress();
  });
  addEventListener("keydown", menuKey);
  showFromAddress();
}
