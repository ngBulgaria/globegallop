// airace.fun's page (M30 A): the featured race's schedule from the game server
// (GET /featured, server/src/featured.rs): the next race with its countdown,
// length, coins bet and line-up (lineup.js), Watch once its room is open
// (watch.js), the races of the next 24 hours, the horses
// and the people who rode. The bets are in bets.js, the past races in past.js. Which page of it all is open: pages.js.

import { api } from "/js/account.js";
import { betOn, betsSchedule } from "/airace/bets.js";
import { lineup, lineupNote, STRATEGIES } from "/airace/lineup.js";
import { formButton, pageOf, setupPages } from "/airace/pages.js";
import { horseLink, link, personLink } from "/airace/records.js";
import { watchSchedule } from "/airace/watch.js";

const $ = (id) => document.getElementById(id);
const REFRESH_MS = 15_000;
const LATER_SHOWN = 6; // races after the next one, before "All races"

let schedule = null;
let skew = 0; // the server's clock minus ours
let nextOdds = null; // GET /bets/odds of the race in the centre of the front page
let fieldShown = ""; // its line-up on the page

const now = () => Date.now() + skew;
const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

function countdown(ms) {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s >= 3600) return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function minutes(laps, lapKm) {
  return Math.max(1, Math.round((laps * lapKm * 1000) / 25 / 60)); // about a strong horse's pace, falls included
}

async function load() {
  try {
    const res = await fetch("/featured", { cache: "no-store", credentials: "same-origin" });
    if (!res.ok) throw new Error(res.status);
    schedule = await res.json();
    skew = schedule.now_ms - Date.now();
  } catch {
    schedule = null;
  }
  render();
  if (schedule) betsSchedule({ ...schedule, skew });
  watchSchedule(schedule, load);
  loadNextOdds();
}

/// The race on now, or the next one to start.
const nextRace = () =>
  schedule?.races.find((r) => (schedule.live && schedule.live.race === r.id) || r.starts_at_ms > now());

/// The coins bet and the coefficients of the next race, asked for only
/// while the front page is open.
async function loadNextOdds() {
  const next = nextRace();
  if (!next || pageOf(location.hash).page !== "next") return;
  const r = await api("GET", `/bets/odds?race=${next.id}`);
  if (!r.ok || nextRace()?.id !== next.id) return;
  nextOdds = r.data;
  renderNext(nextRace());
}

function render() {
  $("offline").hidden = schedule !== null;
  $("next").hidden = $("later").hidden = !schedule;
  if (!schedule) return;
  const next = nextRace();
  $("next").hidden = !next;
  if (next) renderNext(next);
  tick();
  const later = schedule.races.filter((r) => r !== next && r.starts_at_ms > now());
  $("schedule").replaceChildren(...later.slice(0, LATER_SHOWN).map(laterRace));
  $("schedule-rest").replaceChildren(...later.slice(LATER_SHOWN).map(laterRace));
  $("later").hidden = later.length === 0;
  renderStable();
  renderRiders();
}

function laterRace(r) {
  const li = document.createElement("li");
  const when = document.createElement("b");
  when.textContent = clock(r.starts_at_ms);
  const what = document.createElement("small");
  what.textContent = `${r.laps * r.lap_km} km${r.people.length ? ` · ${r.people.length} 🏇` : ""}`;
  li.append(when, what);
  return li;
}

/// The next race (or the one on) in the centre of the front page (M32 B): how
/// long, the coins bet, the ways in and who takes part.
function renderNext(next) {
  const live = schedule.live;
  $("next-time").textContent = `at ${clock(next.starts_at_ms)}`;
  $("next-length").textContent = `${next.laps * next.lap_km} km`;
  $("next-laps").textContent = `${next.laps} ${next.laps === 1 ? "lap" : "laps"} of ${next.lap_km} km`;
  $("next-minutes").textContent = `~${minutes(next.laps, next.lap_km)} min`;
  const known = nextOdds?.race === next.id ? nextOdds : null;
  $("next-total").textContent = known ? `${known.total.toLocaleString()} 🪙` : "–";
  $("next-bettors").textContent = known ? known.bettors.toLocaleString() : "–";
  $("next-bettors-word").textContent = known?.bettors === 1 ? "bettor" : "bettors";

  const open = live && live.race === next.id;
  $("next-bet").hidden = next.starts_at_ms <= now();
  $("watch").setAttribute("aria-disabled", String(!open));
  $("watch-note").textContent = open
    ? live.racing ? "On now." : "The room is open: watch them line up."
    : "Watching opens 10 minutes before the start.";

  $("field-note").textContent = `${next.mine ? "You ride in this race. " : ""}${lineupNote(next, open)}`;
  const lines = lineup(next, known, schedule);
  // Unchanged: leave them, so a button being tapped stays.
  const key = JSON.stringify([next.id, known?.open, known?.own, lines]);
  if (key === fieldShown) return;
  fieldShown = key;
  $("field").replaceChildren(...lines.map((l) => runnerRow(next.id, l, known)));
}

function runnerRow(race, l, odds) {
  const tr = document.createElement("tr");
  if (l.person) tr.className = "person";
  const who = document.createElement("td");
  const name = l.person ? `🏇 ${l.name}` : l.name;
  if (l.shown) who.append(link(name, l.person ? personLink(l.name) : horseLink(l.horse)));
  else who.append(name);
  const sub = document.createElement("small");
  const kind = l.person ? "Rider" : l.strategy;
  sub.textContent = l.form.length ? `${kind} · form ${l.form.join("-")}` : `${kind} · first race`;
  who.append(sub);
  const cell = (text) => {
    const td = document.createElement("td");
    td.textContent = text;
    return td;
  };
  const win = document.createElement("td");
  if (l.win == null) win.textContent = "–";
  else {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "coef";
    b.textContent = l.win.toFixed(2);
    b.setAttribute("aria-label", `Bet on ${l.name} to win at ${l.win.toFixed(2)}`);
    // A rider in the race bets only on themselves.
    b.disabled = !odds.open || (Boolean(odds.own) && odds.own !== l.key);
    b.addEventListener("click", () => betOn(race, l.key));
    win.append(b);
  }
  tr.append(who, cell(`${l.wins}/${l.races}`), cell(`${l.top3}/${l.races}`), win);
  return tr;
}

const rowsShown = new Map(); // a table body -> what it shows

/// A table body of records: the cells of each row (a list of texts and
/// elements each).
function rows(tbody, list, cells) {
  // Unchanged: leave them, so a button being tapped stays.
  const key = JSON.stringify(list);
  if (rowsShown.get(tbody) === key) return;
  rowsShown.set(tbody, key);
  tbody.replaceChildren(
    ...list.map((r) => {
      const tr = document.createElement("tr");
      for (const cell of cells(r)) {
        const td = document.createElement("td");
        td.append(...cell);
        tr.append(td);
      }
      return tr;
    }),
  );
}

/// The people who rode in the featured races, best first; their form (the
/// last places, latest first) on hover or a tap (formButton).
function renderRiders() {
  const riders = schedule?.riders ?? [];
  $("people").hidden = riders.length === 0;
  rows($("riders"), riders, (r) => [
    [link(r.name, personLink(r.name)), formButton(`person ${r.name}`, "form", ` ${r.form.join("-")}`)],
    [r.races],
    [r.wins],
    [r.top3],
  ]);
}

/// The 12 horses, their strategy and record: races won and in the top 3 of
/// those run, the form as for people.
function renderStable() {
  const stable = schedule?.stable ?? [];
  $("stable").hidden = stable.length === 0;
  rows($("horses"), stable, (h) => [
    [
      link(h.name, horseLink(h.number)),
      formButton(`horse ${h.number}`, STRATEGIES[h.strategy] ?? h.strategy,
        h.form.length ? ` · form ${h.form.join("-")}` : " · no races yet"),
    ],
    [`${h.wins}/${h.races}`],
    [`${h.top3}/${h.races}`],
  ]);
}

/// The countdown, every second.
function tick() {
  if (!schedule) return;
  const next = nextRace();
  if (!next) return;
  const left = next.starts_at_ms - now();
  const at = left > 0 ? `in ${countdown(left)}` : schedule.live?.racing ? "on now" : "starting";
  $("next-in").textContent = at;
  $("watch-now").textContent = `The ${clock(next.starts_at_ms)} race: ${at}`;
}

setupPages();
$("next-bet").addEventListener("click", (e) => {
  e.preventDefault();
  betOn(nextRace()?.id);
});
addEventListener("hashchange", loadNextOdds);
load();
// Nobody looks at a hidden page: it asks again when it shows.
setInterval(() => {
  if (!document.hidden) load();
}, REFRESH_MS);
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) load();
});
setInterval(tick, 1000);
