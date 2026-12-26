// Records on airace.fun (M30 E2): a page for every horse and for every person
// shown on airace.fun, with charts (charts.js). A page has its own address, #horse=3 or #person=Name,
// so it can be shared and the back button works (pages.js shows it).
// From the server: /records/horse, /records/person (server/src/records.rs).

import { api } from "/js/account.js";
import { marked, rides } from "/airace/lineup.js";
import { pageOf } from "/airace/pages.js";
import { ordinal, placesChart, profitChart, shareBars } from "/airace/charts.js";

const $ = (id) => document.getElementById(id);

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

const pct = (v) => `${Math.round(v * 100)}%`;
export const signedCoins = (n) => `${n > 0 ? "+" : ""}${Math.round(n).toLocaleString()} 🪙`;
/// "Dec 21, 15:30".
export const when = (ms) =>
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

// ---- A horse's or a person's page ---------------------------------------------

let routed = 0; // pages asked for, so a slow answer for an old one is dropped

/// Fills in the record page, if the address asks for one.
async function route() {
  const mine = ++routed;
  const { page, kind, value } = pageOf(location.hash);
  if (page !== "record") return;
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
export function tiles(list) {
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

/// A horse whose code an AI model writes (M31 C): which one isn't said until its makers have agreed.
function writtenByAi() {
  const more = node("p", "Its code, and what the AI decided on the way (decisions.md), are ", "note");
  const link = node("a", "in the horses' folders on GitHub");
  link.href = "https://github.com/ngBulgaria/globegallop/tree/main/horses";
  more.append(link, ".");
  return [
    node("p", "An AI model writes the code that rides this horse, a new version at most once a week. Each one has to pass a " +
      "riding test, and a person reads it before it races."),
    more,
  ];
}

function horsePage(h) {
  $("record-title").textContent = marked(h.name, h);
  $("record-sub").textContent = `No. ${h.number} · ${rides(h)} · an AI horse`;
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
    h.coded
      ? section("How it rides", ...writtenByAi())
      : section("How it rides", settings,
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
      text: `${k.won} of ${k.bets} (${pct(k.won / k.bets)}) · ${signedCoins(k.profit)}`,
    }));
    const points = b.over_time.map((o) => ({ profit: o.profit, tip: `${when(o.at_ms)} · ${signedCoins(o.profit)}` }));
    const best = node("ol", undefined, "mybets");
    for (const w of b.best) {
      const li = node("li", undefined, "won");
      const what = node("span");
      const names = w.picks.map((n) => n ?? "A rider");
      what.append(node("b", betText(w.kind, names)), node("small", `${when(w.starts_at_ms)} · ${signedCoins(w.stake).replace("+", "")} at ${w.coefficient.toFixed(2)}`));
      li.append(what, node("span", `won ${signedCoins(w.payout).replace("+", "")}`, "result"));
      best.append(li);
    }
    parts.push(section("Betting",
      tiles([["bets", b.bets], ["won", `${b.won} (${pct(b.won / b.bets)})`], ["staked", b.staked.toLocaleString()], ["profit", signedCoins(b.profit)]]),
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
/// A bet in words: "Ironhoof to win".
export const betText = (kind, names) => BET_TEXT[kind]?.(names) ?? kind;

addEventListener("hashchange", route);
route();
