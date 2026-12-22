// Bets on airace.fun (M30 E): the odds of a race to come, a bet slip for the
// four kinds, your wallet and your bets. The server takes every bet at the
// coefficient shown, locked when it is placed (server/src/bets.rs):
// GET /bets/odds?race=, POST /bets/quote, POST /bets, GET /bets.
// Play money only: coins can't be bought, sent or cashed out.

import { api } from "/js/account.js";
import { STRATEGIES } from "/airace/lineup.js";
import { pageOf, pager } from "/airace/pages.js";
import { betText, signedCoins, tiles, when } from "/airace/records.js";

const $ = (id) => document.getElementById(id);

const KINDS = {
  win: { picks: 1, name: "Win", help: "Your pick wins the race." },
  top3: { picks: 1, name: "Top 3", help: "Your pick finishes 1st, 2nd or 3rd." },
  exact: { picks: 3, name: "Exact top 3", help: "The first three, in that order. Hard, and it pays the most." },
  h2h: { picks: 2, name: "Head to head", help: "The first finishes ahead of the second, whatever their places." },
};
const SLOTS = {
  win: ["Winner"],
  top3: ["In the top 3"],
  exact: ["1st", "2nd", "3rd"],
  h2h: ["Ahead", "Behind"],
};

const ERRORS = {
  bets_closed: "Bets on that race are closed: it has started.",
  bad_bet: "That isn't a bet we take: check the picks and the stake.",
  own_horse_only: "You ride in this race: you can bet only on yourself, to win or the top 3.",
  no_coins: "You don't have that many coins.",
  signed_out: "Sign in to bet.",
};

let schedule = null; // airace.js's, for the races and the records
let signedIn = false;
let race = null; // the race the slip is for (its id)
let odds = null; // GET /bets/odds of that race
let kind = "win";
let picks = [null];
let quoted = null; // the coefficient the server quoted for the slip
let quoteFor = ""; // the slip it was quoted for
let wallet = null;
let mine = null; // GET /bets: { coins, open, past, page, pages, totals }
let minePage = 1; // of the finished bets
let formOpen = null; // the runner (key) whose form a tap opened in the odds table

const coins = (n) => `${Math.round(n).toLocaleString()} 🪙`;
const coef = (c) => (c == null ? "–" : c.toFixed(2));
const now = () => Date.now() + (schedule ? schedule.skew : 0);
const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/// Is `value` other than when last asked for this `part` of the page? What
/// didn't change isn't drawn again: a list being picked from would close.
const drawn = {};
function changed(part, value) {
  const key = JSON.stringify(value);
  if (drawn[part] === key) return false;
  drawn[part] = key;
  return true;
}

/// The races still taking bets, from the schedule: those not started.
const upcoming = () => (schedule?.races ?? []).filter((r) => r.starts_at_ms > now());

/// A runner's name as the pages show it.
const runnerName = (r) => r?.name ?? "A rider";

/// The stable's record of a horse, or a person's, for a runner.
function record(runner) {
  if (runner.horse != null) return schedule?.stable?.find((h) => h.number === runner.horse);
  return schedule?.riders?.find((p) => p.name === runner.name);
}

/// The schedule changed (airace.js, every 15 s): keep the slip on its race
/// while it takes bets, else move to the next one.
export function betsSchedule(s) {
  schedule = s;
  const races = upcoming();
  const select = $("bet-race");
  if (changed("races", races.map((r) => r.id))) {
    select.replaceChildren(
      ...races.map((r) => {
        const o = document.createElement("option");
        o.value = r.id;
        o.textContent = `${clock(r.starts_at_ms)} · ${r.laps * r.lap_km} km`;
        return o;
      }),
    );
  }
  $("bet").hidden = races.length === 0;
  if (!races.some((r) => r.id === race)) {
    race = races[0]?.id ?? null;
    resetSlip();
  }
  if (race != null && select.value !== String(race)) select.value = race;
  loadOdds();
}

/// Signed in or out (airace-account.js): the wallet and your bets.
export function betsAccount(isIn) {
  if (isIn === signedIn && wallet != null) return;
  signedIn = isIn;
  loadMine();
  render();
}

/// Your finished bets were deleted with your records (airace-account.js).
export function betsDeleted() {
  minePage = 1;
  loadMine();
}

/// Opens the Bet page with that race on the slip (M32 B, from the front page):
/// `key` picked to win, or no pick yet. A race already started: the next one.
export function betOn(id, key = null) {
  if (upcoming().some((r) => r.id === id) && (race !== id || key)) {
    if (race !== id) odds = null;
    race = id;
    kind = "win";
    resetSlip();
    picks[0] = key;
    $("bet-race").value = id;
    render();
  }
  location.hash = "bet"; // asks for the odds (below)
}

/// The odds of the slip's race, asked for only while the Bet page is open.
async function loadOdds() {
  if (race == null || pageOf(location.hash).page !== "bet") return;
  const asked = race;
  const r = await api("GET", `/bets/odds?race=${asked}`);
  if (asked !== race) return;
  odds = r.ok ? r.data : null;
  if (odds?.own) {
    // A rider bets only on themselves.
    if (kind !== "win" && kind !== "top3") kind = "win";
    picks = [odds.own];
  }
  if (!odds) message(r.data.error === "bets_closed" ? ERRORS.bets_closed : "Can't get the odds right now.");
  render();
  quote();
}

async function loadMine() {
  if (!signedIn) {
    wallet = null;
    mine = null;
    minePage = 1;
    changed("mine", null);
    return renderMine();
  }
  const asked = minePage;
  const r = await api("GET", `/bets?page=${asked}`);
  if (asked !== minePage) return; // another page meanwhile
  if (r.status === 401) {
    signedIn = false;
    loadMine(); // forgets the wallet and the bets
    return render();
  }
  // Didn't get through: the coins last known stay in the top bar.
  if (r.ok) wallet = r.data.coins;
  $("mybets-failed").hidden = r.ok;
  if (r.ok) {
    mine = r.data;
    minePage = mine.page;
  }
  renderMine();
  render();
}

function resetSlip() {
  picks = Array(KINDS[kind].picks).fill(null);
  quoted = null;
  quoteFor = "";
  message("");
}

function message(text, good = false) {
  $("slip-msg").textContent = text;
  $("slip-msg").classList.toggle("good", good);
}

/// The slip is complete: a pick in every slot, none twice.
const complete = () => picks.every((p) => p) && new Set(picks).size === picks.length;

/// Asks the server for the slip's coefficient (it moves with the money).
async function quote() {
  if (race == null || !odds?.open || !complete()) {
    quoted = null;
    return renderSlip();
  }
  const key = `${race}:${kind}:${picks.join(",")}`;
  const r = await api("POST", "/bets/quote", { race, kind, picks });
  if (key !== `${race}:${kind}:${picks.join(",")}`) return; // the slip changed meanwhile
  quoted = r.ok ? r.data.coefficient : null;
  quoteFor = key;
  if (!r.ok) message(ERRORS[r.data.error] ?? "Can't quote that bet right now.");
  renderSlip();
}

function stake() {
  const n = Math.floor(Number($("slip-stake").value));
  return Number.isFinite(n) ? n : 0;
}

async function place() {
  if (!signedIn) return message(ERRORS.signed_out);
  if (!complete() || quoted == null) return;
  const s = stake();
  if (s < 1) return message("Stake at least 1 coin.");
  if (wallet != null && s > wallet) return message(ERRORS.no_coins);
  $("slip-place").disabled = true;
  const r = await api("POST", "/bets", { race, kind, picks, stake: s, coefficient: quoted });
  $("slip-place").disabled = false;
  if (r.ok) {
    wallet = r.data.coins;
    message(`Bet placed at ${coef(r.data.coefficient)}: it pays ${coins(payout(s, r.data.coefficient))} if it comes in.`, true);
    loadMine();
    loadOdds(); // money moves the coefficients
    return;
  }
  if (r.data.error === "odds_changed") {
    quoted = r.data.coefficient;
    renderSlip();
    return message(`The coefficient moved to ${coef(quoted)}. Tap Place bet again to take it.`);
  }
  if (r.status === 401) {
    signedIn = false;
    render();
  }
  message(ERRORS[r.data.error] ?? (r.status === 0 ? "Can't reach the server." : "Something went wrong."));
}

/// What a bet pays back, stake included (the server's rounding: down).
const payout = (s, c) => Math.floor((s * Math.round(c * 100)) / 100);

function setKind(k) {
  if (odds?.own && k !== "win" && k !== "top3") return message(ERRORS.own_horse_only);
  const keep = picks[0];
  kind = k;
  resetSlip();
  picks[0] = odds?.own ?? keep;
  render();
  quote();
}

/// A coefficient tapped in the odds table: that bet on the slip.
function pick(k, key) {
  if (odds?.own && key !== odds.own) return message(ERRORS.own_horse_only);
  kind = k;
  resetSlip();
  picks[0] = key;
  render();
  quote();
  $("slip").scrollIntoView({ behavior: "smooth", block: "nearest" });
}

function render() {
  renderKinds();
  renderOdds();
  renderSlip();
  $("bet-signed-out").hidden = signedIn;
  $("wallet").hidden = !signedIn || wallet == null;
  if (wallet != null) {
    $("wallet").textContent = coins(wallet);
    $("wallet").setAttribute("aria-label", `Your coins: ${wallet.toLocaleString()}. My bets`);
  }
}

function renderKinds() {
  $("bet-kinds").replaceChildren(
    ...Object.entries(KINDS).map(([k, info]) => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = info.name;
      b.setAttribute("aria-pressed", String(k === kind));
      b.disabled = Boolean(odds?.own) && k !== "win" && k !== "top3";
      b.addEventListener("click", () => setKind(k));
      return b;
    }),
  );
  $("bet-help").textContent = odds?.own ? ERRORS.own_horse_only : KINDS[kind].help;
}

function renderOdds() {
  const runners = odds?.runners ?? [];
  const state = $("odds-state");
  if (!odds) state.textContent = "";
  else if (!odds.open) state.textContent = "Bets are closed: the race has started.";
  else if (odds.state === "planned") {
    state.textContent = "The field is set 10 minutes before the start: until then a person taking a seat replaces the least-backed horse, and bets on it are given back.";
  } else state.textContent = "The field is set. Bets close at the start.";
  if (!changed("odds", [odds, kind, picks[0], runners.map(record)])) return;
  $("odds").replaceChildren(
    ...runners.map((r) => {
      const tr = document.createElement("tr");
      if (r.person) tr.className = "person";
      const rec = record(r);
      tr.append(runnerCell(r, rec), oddsCell(r, "win"), oddsCell(r, "top3"));
      return tr;
    }),
  );
}

/// A runner's name and strategy; their form (the last places) shows while the
/// mouse is over the row, or once the name is tapped (M35 B, airace.css).
function runnerCell(r, rec) {
  const td = document.createElement("td");
  const b = document.createElement("button");
  b.type = "button";
  b.className = "runner";
  b.setAttribute("aria-expanded", String(formOpen === r.key));
  const name = document.createElement("b");
  name.textContent = (r.person ? "🏇 " : "") + runnerName(r);
  const sub = document.createElement("small");
  sub.textContent = r.person ? "rider" : (STRATEGIES[rec?.strategy] ?? "");
  const form = document.createElement("span");
  form.className = "form";
  form.textContent = rec?.form?.length ? ` · form ${rec.form.join("-")}` : " · first race";
  sub.append(form);
  b.append(name, sub);
  b.addEventListener("click", () => {
    formOpen = formOpen === r.key ? null : r.key;
    for (const other of $("odds").querySelectorAll(".runner")) {
      other.setAttribute("aria-expanded", String(other === b && formOpen === r.key));
    }
  });
  td.append(b);
  return td;
}

function oddsCell(runner, k) {
  const td = document.createElement("td");
  const b = document.createElement("button");
  b.type = "button";
  b.className = "coef";
  b.textContent = coef(runner[k]);
  b.disabled = !odds.open || (Boolean(odds.own) && runner.key !== odds.own);
  b.setAttribute("aria-pressed", String(kind === k && picks[0] === runner.key));
  b.setAttribute("aria-label", `${runnerName(runner)}, ${KINDS[k].name}, ${coef(runner[k])}`);
  b.addEventListener("click", () => pick(k, runner.key));
  td.append(b);
  return td;
}

function renderSlip() {
  renderPicks();
  const s = stake();
  const fresh = quoted != null && quoteFor === `${race}:${kind}:${picks.join(",")}`;
  $("slip-coef").textContent = fresh ? coef(quoted) : "–";
  $("slip-pays").textContent = fresh && s > 0 ? coins(payout(s, quoted)) : "–";
  $("slip-place").disabled = !signedIn || !odds?.open || !fresh || s < 1;
}

function renderPicks() {
  const runners = odds?.runners ?? [];
  if (!changed("picks", [race, kind, picks, odds?.own, runners.map((r) => [r.key, r.name])])) return;
  $("slip-picks").replaceChildren(
    ...SLOTS[kind].map((label, i) => {
      const row = document.createElement("label");
      const text = document.createElement("span");
      text.textContent = label;
      const select = document.createElement("select");
      const none = document.createElement("option");
      none.value = "";
      none.textContent = "Pick…";
      select.append(none);
      for (const r of runners) {
        const o = document.createElement("option");
        o.value = r.key;
        o.textContent = runnerName(r);
        o.disabled = picks.some((p, j) => j !== i && p === r.key) || (Boolean(odds?.own) && r.key !== odds.own);
        select.append(o);
      }
      select.value = picks[i] ?? "";
      select.addEventListener("change", () => {
        picks[i] = select.value || null;
        quoted = null;
        message("");
        renderOdds();
        renderSlip();
        quote();
      });
      row.append(text, select);
      return row;
    }),
  );
}

/// The My bets page (M32 C): what the finished bets come to, the open ones
/// (the next race first), then the finished ones, a page at a time.
function renderMine() {
  $("mybets").hidden = !signedIn;
  $("mybets-out").hidden = signedIn;
  if (!mine || !changed("mine", mine)) return;
  const { open, past, totals } = mine;
  $("mybets-none").hidden = open.length + past.length > 0;
  $("mybets-totals").replaceChildren(
    ...(totals.bets
      ? [tiles([
          ["finished bets", totals.bets.toLocaleString()],
          ["won", `${totals.won} (${Math.round((totals.won / totals.bets) * 100)}%)`],
          ["staked", coins(totals.staked)],
          [totals.profit < 0 ? "lost" : "profit", signedCoins(totals.profit)],
        ])]
      : []),
  );
  $("mybets-open-part").hidden = open.length === 0;
  $("mybets-open").replaceChildren(...open.map(betItem));
  $("mybets-past-part").hidden = past.length === 0;
  $("mybets-list").replaceChildren(...past.map(betItem));
  pager($("mybets-pages"), mine, (to) => {
    minePage = to;
    loadMine();
  });
}

function betItem(b) {
  const li = document.createElement("li");
  li.className = b.state;
  const what = document.createElement("span");
  const title = document.createElement("b");
  title.textContent = betText(b.kind, b.picks.map((p) => p.name ?? "A rider"));
  const sub = document.createElement("small");
  sub.textContent = `${when(b.starts_at_ms)} race · ${coins(b.stake)} at ${coef(b.coefficient)}`;
  what.append(title, sub);
  const result = document.createElement("span");
  result.className = "result";
  result.textContent = {
    open: `pays ${coins(payout(b.stake, b.coefficient))}`,
    won: signedCoins(b.payout - b.stake),
    lost: signedCoins(-b.stake),
    refunded: "given back",
  }[b.state] ?? b.state;
  li.append(what, result);
  return li;
}

$("bet-race").addEventListener("change", () => {
  race = Number($("bet-race").value);
  odds = null;
  resetSlip();
  render();
  loadOdds();
});
$("slip-stake").addEventListener("input", () => renderSlip());
for (const b of document.querySelectorAll("[data-stake]")) {
  b.addEventListener("click", () => {
    const add = b.dataset.stake;
    $("slip-stake").value = add === "max" ? (wallet ?? 0) : stake() + Number(add);
    renderSlip();
  });
}
$("slip-place").addEventListener("click", place);
addEventListener("hashchange", () => {
  loadOdds();
  if (pageOf(location.hash).page === "mybets") loadMine();
});
// Settled bets come with the results: look again now and then while some are
// open, or while the coins haven't come yet.
setInterval(() => {
  if (signedIn && !document.hidden && (wallet == null || mine?.open.length)) loadMine();
}, 30_000);
render();
