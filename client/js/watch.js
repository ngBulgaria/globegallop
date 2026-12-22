// Watch mode ("Spectate" in the menu): follow the leader, step through riders with
// ◀ ▶, or find one by name (menu and watch bar).

import { app, $, options } from "./app.js";
import { typing } from "./input.js";
import { nameFor } from "./names.js";
import { NameSearch } from "./search.js";
import { send } from "./connection.js";
import { showFlash, setText, displayName } from "./hud.js";
import { formatKm } from "./format.js";
import { start } from "./lobby.js";
import { quitGame } from "./quit.js";

const FOLLOW_WAIT_MS = 2000; // how long a pick may take to show up

/// Watching: follow someone else (0 the leader, 1 next, 2 previous).
export function watchPick(pick) {
  if (!app.started || !app.watchMode) return;
  app.watchAuto = pick === 0;
  app.following = null;
  send(app.game.watch_pick(pick));
}

/// Follow a rider picked by name.
export function watchRider(entry) {
  if (!app.started || !app.watchMode) return;
  app.watchAuto = false;
  app.following = {
    id: entry.id,
    name: entry.bot ? `${entry.name}™` : entry.name,
    until: performance.now() + FOLLOW_WAIT_MS,
    seen: false,
  };
  send(app.game.watch_rider(entry.id));
}

/// Everyone to search: the server's list (`/riders`) online and in the
/// menu, those still racing in a race, the local riders when watching offline.
async function searchEntries() {
  const game = app.game;
  if (app.started && (app.race || !game.is_online)) {
    const racing = app.race?.lines.filter((l) => l.finish === null && !l.out).map((l) => l.id);
    return (racing ?? [...game.rider_ids()]).map((id) => ({
      id,
      name: game.rider_name(id) ?? nameFor(id),
      bot: game.rider_is_bot(id),
    }));
  }
  const res = await fetch("riders", { cache: "no-store" });
  if (!res.ok) throw new Error(`riders: ${res.status}`);
  return (await res.json()).map((r) => ({ id: r.id, name: r.name ?? nameFor(r.id), bot: r.bot }));
}

/// The Spectate page opens: how many are riding, and the search box if the
/// server can tell us who.
export async function refreshSpectate() {
  let riders = null;
  if (!options.forceOffline) {
    try {
      riders = await searchEntries();
    } catch {}
  }
  $("lobby-find").hidden = !riders;
  if (!riders) {
    $("riding-now").textContent = "Can't reach the server: you'll see bots ride offline.";
    return;
  }
  const bots = riders.filter((r) => r.bot).length;
  const count = (n, what) => `${n} ${what}${n === 1 ? "" : "s"}`;
  $("riding-now").textContent = `Riding now: ${count(riders.length - bots, "player")} and ${count(bots, "bot")}.`;
}

function openWatchSearch() {
  $("watch-find").hidden = false;
  $("watch-search").focus();
}

/// Every frame while watching: who it is, and whether a rider picked by
/// name is (still) there.
export function updateWatchBar() {
  const { game, following } = app;
  if (following) {
    if (game.player_id === following.id) {
      following.seen = true;
    } else if (following.seen || performance.now() > following.until) {
      showFlash(`${following.name} ${following.seen ? "left the game" : "isn't in the game now"} · spectating the leader`, 2.5);
      app.following = null;
      app.watchAuto = true;
    }
  }
  const ride = app.race ? "" : ` · ${formatKm(game.player_progress)} km · ★ ${Math.floor(game.player_streak)}`;
  setText($("watch-name"), displayName(game.player_id) + ride);
  setText($("watch-label"), app.watchAuto ? "Spectating the leader" : "Spectating");
  $("watch-best").classList.toggle("on", app.watchAuto);
}

export function setupWatch() {
  $("watch").addEventListener("click", () => start(true));
  $("watch-prev").addEventListener("click", () => watchPick(2));
  $("watch-next").addEventListener("click", () => watchPick(1));
  $("watch-best").addEventListener("click", () => watchPick(0));
  $("watch-leave").addEventListener("click", quitGame);
  addEventListener("keydown", (e) => {
    if (!app.started || !app.watchMode || e.repeat || typing(e)) return;
    const keys = app.settings.keys;
    if (e.code === "Slash") {
      e.preventDefault(); // or the "/" lands in the box
      openWatchSearch();
    } else if (keys.left.includes(e.code)) watchPick(2);
    else if (keys.right.includes(e.code)) watchPick(1);
    else if (["ArrowUp", "KeyW"].includes(e.code) || keys.jump.includes(e.code)) watchPick(0);
  });

  new NameSearch({
    input: $("lobby-search"),
    list: $("lobby-matches"),
    entries: searchEntries,
    onPick: (entry) => start(true, entry),
  });
  new NameSearch({
    input: $("watch-search"),
    list: $("watch-matches"),
    entries: searchEntries,
    onPick: (entry) => {
      $("watch-find").hidden = true;
      watchRider(entry);
    },
  });
  $("watch-search").addEventListener("blur", () => setTimeout(() => ($("watch-find").hidden = true), 160));
  $("watch-search-open").addEventListener("click", () => {
    if ($("watch-find").hidden) openWatchSearch();
    else $("watch-search").blur();
  });
}
