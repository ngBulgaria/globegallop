// The Past races page of airace.fun (M32 C): every featured race that is over,
// a page at a time, latest first (GET /featured/past?page=): when, how long,
// the coins bet, the first three, and Highlights and Full race while it can be
// watched again (watch.js); tapped, the whole order with times. Asked for only
// while the page is open.

import { api } from "/js/account.js";
import { clockTime } from "/js/format.js";
import { pageOf, pager } from "/airace/pages.js";
import { horseLink, link, personLink, when } from "/airace/records.js";

const $ = (id) => document.getElementById(id);
const REFRESH_MS = 60_000;

let page = 1;
let asked = 0; // requests so far: an old one's answer is dropped
let shown = ""; // what is on the page, as the server sent it

const isOpen = () => pageOf(location.hash).page === "past";

async function load() {
  if (!isOpen()) return;
  const mine = ++asked;
  const r = await api("GET", `/featured/past?page=${page}`);
  if (mine !== asked) return;
  $("last-none").hidden = r.ok && r.data.races.length > 0;
  $("last-none").textContent = r.ok ? "No races yet." : "Can't get the past races right now.";
  if (!r.ok) return;
  page = r.data.page;
  $("last").hidden = r.data.races.length === 0;
  // Unchanged: leave them, so what is opened stays open.
  const key = JSON.stringify(r.data);
  if (key === shown) return;
  shown = key;
  const opened = new Set([...$("results").querySelectorAll("details[open]")].map((d) => d.dataset.race));
  $("results").replaceChildren(...r.data.races.map((race, i) => raceItem(race, i === 0 || opened.has(String(race.id)))));
  pager($("results-pages"), r.data, (to) => {
    page = to;
    load();
    scrollTo(0, 0);
  });
}

export const raceTitle = (race) => `${when(race.starts_at_ms)} · ${race.laps * race.lap_km} km`;

/// A past race in a list, `open` with its whole order.
export function raceItem(race, open) {
  const details = document.createElement("details");
  details.dataset.race = race.id;
  details.open = open;
  const head = document.createElement("summary");
  const title = document.createElement("b");
  title.textContent = raceTitle(race);
  const podium = document.createElement("span");
  podium.textContent = race.lines.length
    ? race.lines.slice(0, 3).map((l, k) => `${k + 1}. ${l.name ?? "A rider"}`).join("  ")
    : "no finishers";
  const bets = document.createElement("small");
  bets.textContent = race.bettors
    ? `${race.total.toLocaleString()} 🪙 bet by ${race.bettors.toLocaleString()}`
    : "no bets";
  head.append(title, podium, bets);
  if (race.replay) {
    const again = document.createElement("span");
    again.className = "again";
    again.append(link("▶ Highlights", `#highlights=${race.id}`), link("▶ Full race", `#replay=${race.id}`));
    head.append(again);
  }
  const order = document.createElement("ol");
  order.className = "field";
  order.append(
    ...race.lines.map((l, k) => {
      const li = document.createElement("li");
      if (!l.bot) li.className = "person";
      const href = l.bot ? l.horse != null && horseLink(l.horse) : l.name && personLink(l.name);
      const name = l.name ?? "A rider";
      li.append(`${k + 1}. `, href ? link(name, href) : name);
      if (l.mine) li.append(" (you)");
      li.append(l.finish != null ? ` · ${clockTime(l.finish)}` : l.out ? " · left" : "");
      return li;
    }),
  );
  details.append(head, order);
  const li = document.createElement("li");
  li.append(details);
  return li;
}

addEventListener("hashchange", load);
setInterval(() => {
  if (!document.hidden) load();
}, REFRESH_MS);
load();
