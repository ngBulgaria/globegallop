// The leaderboard page: riders by km, knock-offs or falls, this week, this
// month or all time, ten to a page, and your own place under them
// (GET /leaderboard, see server/src/auth.rs).

import { app, $, options } from "./app.js";
import { boardNumbers } from "./format.js";

const PAGE_ROWS = 10; // as the server's BOARD_PAGE
/// The period in a sentence.
const WHEN = { week: " this week", month: " this month", all: "" };
const MEDALS = ["🥇", "🥈", "🥉"];

let by = "km"; // "km" | "unseats" | "falls"
let period = "all"; // "week" | "month" | "all"
let board = null; // the page shown: { page, pages, rows, you }
let asked = 0; // a counter, so a slow answer can't replace a newer one

/// Both rows of tabs: what it is sorted by, and which time it covers.
const tabs = () => document.querySelectorAll("[data-by], [data-period]");

/// Gets and shows page `page`. The board already shown stays meanwhile.
async function load(page) {
  const ask = ++asked;
  let answer = null;
  let problem = "Can't reach the leaderboard. Try again in a while.";
  if (!options.forceOffline) {
    try {
      const res = await fetch(`leaderboard?by=${by}&period=${period}&page=${page}`, { cache: "no-store" });
      if (res.ok) answer = await res.json();
      else if (res.status === 429) problem = "That was a lot of pages: wait a minute.";
    } catch {}
  }
  if (ask !== asked) return;
  if (answer) board = answer;
  render(answer ? "" : problem);
}

function render(problem) {
  for (const tab of tabs()) {
    tab.setAttribute("aria-pressed", String(tab.dataset.by === by || tab.dataset.period === period));
  }
  const rows = problem ? [] : board.rows;
  const you = problem ? null : board.you;
  $("board-rows").replaceChildren(...rows.map((r) => boardRow(r, r.rank === you?.rank)));
  $("board-note").textContent = problem || (rows.length ? "" : `Nobody yet${WHEN[period]}: be the first!`);
  $("board-pager").hidden = rows.length === 0 || board.pages === 1;
  if (rows.length) {
    $("board-page").textContent = `${board.page} / ${board.pages}`;
    $("board-prev").disabled = board.page <= 1;
    $("board-next").disabled = board.page >= board.pages;
  }
  $("board-you").hidden = !you;
  if (you) $("board-you").replaceChildren(...boardRow(you, true).children);
  $("board-join").hidden = Boolean(you || problem);
  $("board-join").textContent = howToJoin();
}

/// Why you aren't on this board.
function howToJoin() {
  const { signed_in, name } = app.account.state;
  if (!signed_in) return "Sign in and save a name to get on the board";
  if (!name) return "Save a name to get on the board";
  return {
    km: "Ride online to get on this board",
    unseats: "Knock a player off to get on this board",
    falls: `No falls${WHEN[period]}. Impressive!`,
  }[by];
}

/// Place, name with the other two numbers under it, and the number the
/// board is sorted by.
function boardRow(row, mine) {
  const li = document.createElement("li");
  li.classList.toggle("mine", mine);
  const { main, rest } = boardNumbers(row, by);
  const part = (tag, cls, text) => {
    const el = document.createElement(tag);
    el.className = cls;
    el.textContent = text;
    return el;
  };
  const who = part("span", "board-who", "");
  who.append(part("b", "", row.name), part("small", "", rest));
  li.append(part("span", "board-rank", MEDALS[row.rank - 1] ?? `#${row.rank}`), who, part("span", "board-main", main));
  return li;
}

/// The leaderboard page opens.
export function refreshLeaderboard() {
  return load(board?.page ?? 1);
}

export function setupLeaderboard() {
  for (const tab of tabs()) {
    tab.addEventListener("click", () => {
      by = tab.dataset.by ?? by;
      period = tab.dataset.period ?? period;
      load(1);
    });
  }
  $("board-prev").addEventListener("click", () => load(board.page - 1));
  $("board-next").addEventListener("click", () => load(board.page + 1));
  // Your own row: to the page you are on.
  $("board-you").addEventListener("click", () => load(Math.ceil(board.you.rank / PAGE_ROWS)));
}
