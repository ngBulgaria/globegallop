// Records and leaderboards on airace.fun (M30 E2): leaderboards of bettors by
// profit and of horses and riders by wins (this week, this month, all time),
// and a page for every horse and for every person shown on airace.fun, with
// charts (charts.js). A page has its own address, #horse=3 or #person=Name,
// so links and the back button work; the front page shows again without one.
// From the server: /records/board, /records/horse, /records/person
// (server/src/records.rs).

import { api } from "/js/account.js";
import { STRATEGIES } from "/airace/bets.js";
import { ordinal, placesChart, profitChart, shareBars } from "/airace/charts.js";

const $ = (id) => document.getElementById(id);

const BOARDS = {
  bettors: { name: "Bettors", head: ["Bettor", "Bets", "Won", "Profit"] },
  horses: { name: "Horses", head: ["Horse", "Races", "Wins", "Top 3"] },
  riders: { name: "Riders", head: ["Rider", "Races", "Wins", "Top 3"] },
};
const PERIODS = { week: "This week", month: "This month", all: "All time" };
const KINDS = { win: "Win", top3: "Top 3", exact: "Exact top 3", h2h: "Head to head" };
/// What each setting of a horse means (shared/src/horses.rs), and how to show its number.
const SETTINGS = {
  bends: ["Bends", "how much of the steering it dares to use in bends (over 1: faster than is safe)", (v) => `×${v}`],
  slingshot_at: ["Slingshot", "the tow charge at which it pulls out of a slipstream to pass", (v) => pct(v)],
  draft: ["Slipstream", "how far ahead it looks for a slipstream, times a plain bot's", (v) => `×${v}`],
  go_at: ["Goes at", "how far into the race it starts to slingshot past", (v) => pct(v)],
  kicks: ["Kicks", "how often it kicks a rider beside it, times a plain bot", (v) => `×${v}`],
  stomps: ["Stomps", "how often it jumps onto a rider ahead, times a plain bot", (v) => `×${v}`],
  orbs: ["Orbs", "how far ahead it looks for orbs, times a plain bot", (v) => `×${v}`],
  cast: ["Spells", "how readily it casts a spell when it helps, times a plain bot", (v) => `×${v}`],
  boosts: ["Boosts", "how far ahead it looks for speed pads and ramps, times a plain bot", (v) => `×${v}`],
};

let board = "bettors";
let period = "week";

const pct = (v) => `${Math.round(v * 100)}%`;
const coins = (n) => `${n > 0 ? "+" : ""}${Math.round(n).toLocaleString()} 🪙`;
const when = (ms) =>
  new Date(ms).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });

/// The address of a horse's or a person's page.
export const horseLink = (number) => `#horse=${number}`;
export const personLink = (name) => `#person=${encodeURIComponent(name)}`;

/// A link to a page, its text the name.
export function link(text, href) {
  const a = document.createElement("a");
  a.href = href;
  a.textContent = text;
  return a;
}

function node(tag, text, className) {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  if (className) e.className = className;
  return e;
}

// ---- Leaderboards ------------------------------------------------------------------

function tabs(id, options, current, pick) {
  $(id).replaceChildren(
    ...Object.entries(options).map(([key, label]) => {
      const b = node("button", typeof label === "string" ? label : label.name);
      b.type = "button";
      b.setAttribute("aria-pressed", String(key === current));
      b.addEventListener("click", () => pick(key));
      return b;
    }),
  );
}

async function loadBoard() {
  tabs("board-of", BOARDS, board, (k) => ((board = k), loadBoard()));
  tabs("board-period", PERIODS, period, (k) => ((period = k), loadBoard()));
  const asked = `${board}/${period}`;
  const r = await api("GET", `/records/board?of=${board}&period=${period}`);
  if (asked !== `${board}/${period}`) return;
  const head = BOARDS[board].head;
  $("board-head").replaceChildren(node("th", "#"), ...head.map((h) => node("th", h)));
  const rows = r.ok ? r.data.rows : [];
  $("board-rows").replaceChildren(...rows.map(boardRow));
  let note = "";
  if (!r.ok) note = "Can't get the leaderboard right now.";
  else if (!rows.length) note = period === "all" ? "Nobody yet." : `Nobody yet ${PERIODS[period].toLowerCase()}.`;
  else if (board !== "horses") note = "People are shown only if they chose to be, on their profile.";
  $("board-note").textContent = note;
}

function boardRow(r) {
  const tr = document.createElement("tr");
  const name = board === "horses" ? link(r.name, horseLink(r.number)) : link(r.name, personLink(r.name));
  const cells = board === "bettors"
    ? [r.bets, `${r.won} (${pct(r.won / r.bets)})`, coins(r.profit)]
    : [r.races, r.wins, r.top3];
  const who = node("td");
  who.append(name);
  tr.append(node("td", r.rank), who, ...cells.map((c) => node("td", String(c))));
  if (board === "bettors") tr.lastChild.className = r.profit >= 0 ? "up" : "down";
  return tr;
}

// ---- A horse's or a person's page ---------------------------------------------

let routed = 0; // pages asked for, so a slow answer for an old one is dropped

/// The page the address asks for, or the front page.
async function route() {
  const mine = ++routed;
  const hash = decodeURIComponent(location.hash.slice(1));
  const [kind, value] = hash.split(/=(.*)/s);
  const open = (kind === "horse" || kind === "person") && value;
  document.body.classList.toggle("record-open", Boolean(open));
  $("record").hidden = !open;
  if (!open) return;
  scrollTo(0, 0);
  $("record-body").replaceChildren(node("p", "Loading…", "note"));
  $("record-title").textContent = value;
  $("record-sub").textContent = "";
  const r = await api("GET", kind === "horse" ? `/records/horse?number=${Number(value)}` : `/records/person?name=${encodeURIComponent(value)}`);
  if (mine !== routed) return;
  if (!r.ok) {
    $("record-body").replaceChildren(node("p", r.status === 404
      ? kind === "horse" ? "There is no such horse." : "Nobody by that name is shown on airace.fun."
      : "Can't get the record right now.", "note"));
    return;
  }
  if (kind === "horse") horsePage(r.data);
  else personPage(r.data);
}

/// Numbers side by side: [[label, value]].
function tiles(list) {
  const box = node("div", undefined, "tiles");
  for (const [label, value] of list) {
    const t = node("div", undefined, "tile");
    t.append(node("b", String(value)), node("small", label));
    box.append(t);
  }
  return box;
}

function section(title, ...children) {
  const s = node("div", undefined, "record-part");
  s.append(node("p", title, "label"), ...children);
  return s;
}

/// Races, wins, top 3, average place; the places chart.
function riding(rec, who) {
  const parts = [tiles([
    ["races", rec.races],
    ["wins", rec.wins],
    ["top 3", rec.top3],
    ["average place", rec.average ?? "–"],
  ])];
  if (rec.places.length) {
    const points = rec.places.map((p) => ({
      place: p.place,
      tip: `${when(p.at_ms)} · ${p.km} km · ${ordinal(p.place)}`,
    }));
    parts.push(placesChart(points, `${who}'s places, race by race`));
    parts.push(node("p", `Last ${rec.places.length} races, earliest on the left. Form (latest first): ${rec.form.join("-")}.`, "note"));
  } else parts.push(node("p", "No races yet.", "note"));
  return parts;
}

function horsePage(h) {
  $("record-title").textContent = `${h.name}`;
  $("record-sub").textContent = `No. ${h.number} · ${STRATEGIES[h.strategy] ?? h.strategy} · an AI horse`;
  const settings = document.createElement("table");
  settings.className = "stable";
  for (const [key, value] of Object.entries(h.settings ?? {})) {
    const [name, meaning, show] = SETTINGS[key] ?? [key, "", String];
    const tr = document.createElement("tr");
    const what = node("td", name);
    const why = node("td", meaning, "meaning");
    tr.append(what, node("td", show(value)), why);
    settings.append(tr);
  }
  $("record-body").replaceChildren(
    section("Record", ...riding(h, h.name)),
    section("How it rides", settings,
      node("p", "Its strategy and settings change only through a reviewed change to the stable.", "note")),
  );
}

function personPage(p) {
  $("record-title").textContent = p.name;
  $("record-sub").textContent = "A person, shown on airace.fun by their choice";
  const parts = [];
  if (p.riding.races) parts.push(section("Riding", ...riding(p.riding, p.name)));
  const b = p.betting;
  if (b.bets) {
    const kinds = b.by_kind.map((k) => ({
      label: KINDS[k.kind] ?? k.kind,
      share: k.won / k.bets,
      text: `${k.won} of ${k.bets} (${pct(k.won / k.bets)}) · ${coins(k.profit)}`,
    }));
    const points = b.over_time.map((o) => ({ profit: o.profit, tip: `${when(o.at_ms)} · ${coins(o.profit)}` }));
    const best = node("ol", undefined, "mybets");
    for (const w of b.best) {
      const li = node("li", undefined, "won");
      const what = node("span");
      const names = w.picks.map((n) => n ?? "A rider");
      what.append(node("b", betText(w.kind, names)), node("small", `${when(w.starts_at_ms)} · ${coins(w.stake).replace("+", "")} at ${w.coefficient.toFixed(2)}`));
      li.append(what, node("span", `won ${coins(w.payout).replace("+", "")}`, "result"));
      best.append(li);
    }
    parts.push(section("Betting",
      tiles([["bets", b.bets], ["won", `${b.won} (${pct(b.won / b.bets)})`], ["staked", b.staked.toLocaleString()], ["profit", coins(b.profit)]]),
      node("p", "Profit over time", "sublabel"),
      profitChart(points, `${p.name}'s profit, bet by bet`),
      node("p", "Bets that came in, by kind", "sublabel"),
      shareBars(kinds, `${p.name}'s bets that came in, by kind`),
      ...(b.best.length ? [node("p", "Best wins", "sublabel"), best] : []),
    ));
  }
  if (!parts.length) parts.push(node("p", "No races or settled bets yet.", "note"));
  $("record-body").replaceChildren(...parts);
}

const BET_TEXT = {
  win: (n) => `${n[0]} to win`,
  top3: (n) => `${n[0]} in the top 3`,
  exact: (n) => `${n.join(" – ")}, exactly`,
  h2h: (n) => `${n[0]} ahead of ${n[1]}`,
};
const betText = (kind, names) => BET_TEXT[kind]?.(names) ?? kind;

addEventListener("hashchange", route);
route();
loadBoard();
