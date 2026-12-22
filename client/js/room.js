// Race rooms (M19): the Race page (create a race, join one by code or from
// the list of open ones) and the room page (settings, who is ready, Start).
// The server decides everything (server/src/rooms.rs); the page shows the
// room it was last sent. A room has its own address, #race=K7QM: the link to
// share, and what brings a reload back.
//
// When the race starts, the room's connection carries it too: the game takes
// over the screen (lobby.js `startRace`), and `backToRoom` brings the room back.

import {
  Game, clean_race_code, encode_hello, encode_room_leave, encode_room_quit_race,
  encode_room_ready, encode_room_remove, encode_room_settings, encode_room_sit_out,
  encode_room_start, decode_server_msg, featured_horses,
} from "../pkg/gallop_shared.js";
import { app, $, options, KEYS, coarsePointer, UPDATING_MESSAGE } from "./app.js";
import { CLOSE_REPLACED, openSocket } from "./connection.js";
import { raceLength, waitingFor } from "./format.js";
import { clock, countdown, featuredMessage, mySeat, refreshFeatured, serverNow } from "./featured.js";
import { showFlash } from "./hud.js";
import { getReady, leaveFullscreen, saveName, startRace } from "./lobby.js";
import { resetClock } from "./loop.js";
import { closePage, openPage, pageOpen } from "./menu.js";
import { nameFor } from "./names.js";
import { endGame } from "./quit.js";
import { tvEnded } from "./tv.js";
import { updateRequired } from "./updates.js";
import { useGame } from "./world.js";

const RETRY_EVERY_MS = 2000;
const GIVE_UP_AFTER_MS = 30_000; // the server has given our place away by then
const UPDATE_GIVE_UP_MS = 60_000; // an update: the next server keeps our place from when it starts
const LIST_EVERY_MS = 5000;
const RECEIVED_SNAPSHOT = 1; // see Game.receive
/// Why we aren't in a room (protocol NoRoom, and our own).
const WHY = {
  no_such_race: "There is no race with that code (any more).",
  race_full: "That race is full.",
  started: "That private race has already started. Try again once it is over.",
  too_many_races: "There are too many races right now. Join one, or try again in a while.",
  too_many_tries: "Too many tries: wait a few minutes.",
  removed: "The race's creator removed you.",
  idle: "The race closed: nobody did anything for a long time.",
  over: "The featured race is over. The next one opens 10 minutes before its start.",
  full: "The server is full right now. Try again in a while.",
  unreachable: "Can't reach the server. Races with others need it.",
  lost: "The connection to the race was lost.",
  replaced: "You carried on with this race in another tab.",
  outdated: "This page is out of date: reload it to race online.",
};

/// The room we are in or getting into: { code (null: being created), me
/// (member id), view (as last sent), socket (null: not connected), lostAt
/// (ms, 0: never lost), riding (in its race, on the game's screen), left (the
/// seed of the race we left last, undefined: none), back (just reconnected,
/// the room not seen since), updating (the server said it is updating: the
/// next one has our place) }, or null.
let room = null;
let message = ""; // why we are back on the Race page

/// In a race room; while the game is on screen, in its race.
export const inRoom = () => room !== null;

// The token gets this tab back into its room after a reload or a drop.
function loadToken() {
  try {
    return sessionStorage.getItem(KEYS.room) ?? undefined;
  } catch {
    return undefined;
  }
}
function saveToken(token) {
  try {
    if (token) sessionStorage.setItem(KEYS.room, token);
    else sessionStorage.removeItem(KEYS.room);
  } catch {}
}

// ---- Getting in and out ---------------------------------------------------------

/// Into the race with this code, or a new one (null).
async function enterRoom(code) {
  leaveRoom();
  message = "";
  const mine = {
    code, me: 0, view: null, socket: null, lostAt: 0, riding: false, left: undefined, back: false, updating: false,
  };
  room = mine;
  render();
  if (options.forceOffline) return endRoom("unreachable");
  if (await saveName()) {
    if (room !== mine) return;
    room = null;
    leaveFullscreen();
    openPage("profile"); // where the problem is shown; back tries again
    return;
  }
  if (room === mine) connect(mine);
}

async function connect(mine) {
  const answer = await openSocket({
    hello: () => encode_hello(loadToken(), app.playerName, mine.code ? "join" : "create", mine.code ?? undefined),
    answer: (msg) => {
      if (msg?.type === "RoomWelcome") return { stay: true, me: msg.member_id, token: msg.session_token };
      if (msg?.type === "NoRoom") return { why: msg.why };
      if (msg?.type === "ServerFull") return { why: "full" };
      if (msg?.type === "Updating") return { updating: true };
      if (msg?.type === "UpdateRequired") return updateRequired() ? null : { why: "outdated" };
      return undefined;
    },
    opened: (ws, { me, token }) => {
      if (room !== mine) return sayGoodbye(ws); // left meanwhile
      mine.socket = ws;
      mine.me = me;
      mine.back = mine.lostAt > 0;
      mine.lostAt = 0;
      mine.updating = false;
      saveToken(token);
    },
    onMessage: (ws, bytes) => {
      if (room !== mine || mine.socket !== ws) return;
      if (mine.riding && app.game.receive(bytes, performance.now()) === RECEIVED_SNAPSHOT) return;
      receive(decode_server_msg(bytes), bytes);
    },
    onClose: (ws, code) => {
      if (room !== mine || mine.socket !== ws) return;
      mine.socket = null;
      if (code === CLOSE_REPLACED) return endRoom("replaced");
      mine.lostAt = performance.now();
      if (mine.riding) {
        app.socket = null;
        app.connection = "lost";
      }
      render();
      setTimeout(() => room === mine && connect(mine), RETRY_EVERY_MS);
    },
  });
  if (room !== mine || answer?.stay) return;
  // The featured room after an update: the next server opens it again under
  // the same code within moments, so keep trying.
  const featuredRoom = mine.view?.featured_race !== undefined;
  if (answer?.why === "no_such_race" && featuredRoom && mine.lostAt) {
    mine.updating = true;
    render();
  } else if (answer?.updating) {
    // Caught in the middle of an update: the next server has our place.
    mine.updating = true;
    mine.lostAt ||= performance.now();
    render();
  } else if (answer) return endRoom(answer.why);
  const giveUp = mine.updating ? UPDATE_GIVE_UP_MS : GIVE_UP_AFTER_MS;
  if (!mine.lostAt) endRoom("unreachable");
  else if (performance.now() - mine.lostAt > giveUp) endRoom("lost");
  else setTimeout(() => room === mine && connect(mine), RETRY_EVERY_MS);
}

function receive(msg, bytes) {
  if (msg?.type === "NoRoom") return endRoom(msg.why);
  // The connection ends now; the room carries on in the next server.
  if (msg?.type === "Updating") {
    room.updating = true;
    return render();
  }
  if (msg?.type === "RaceStart") return ride(msg.seed, bytes);
  if (msg?.type !== "Room") return;
  room.code = msg.code;
  room.view = msg;
  // The race went on without us for too long, or ended, while we were away.
  if (room.back && room.riding && !whoAmI()?.racing) stopRiding();
  room.back = false;
  if (!pageOpen("room")) openPage("room", `race=${msg.code}`); // just created
  render();
}

const whoAmI = () => room.view?.members.find((m) => m.id === room.me);

// ---- The race --------------------------------------------------------------------

/// The race starts, one is on as we join (we spectate it), or we are back in
/// it after a lost connection.
function ride(seed, bytes) {
  if (seed === room.left) return act(encode_room_quit_race()); // it didn't hear us leave
  const game = Game.online_race(bytes);
  game.set_player_name(whoAmI()?.name);
  const key = `${seed}/${game.lap_length}`;
  app.socket = room.socket;
  app.connection = "online";
  if (room.riding && seed === room.seed) {
    useGame(game, key);
    resetClock();
    showFlash("Reconnected!", 1.5);
  } else {
    room.riding = true;
    startRace(game, key);
    if (game.watching && !whoAmI()?.sits_out) {
      showFlash(room.view?.featured_race !== undefined
        ? "The race started before you were in its room: you watch this one."
        : "Race in progress: spectating. You can ride in the next one.", 4);
    }
  }
  room.seed = seed;
}

/// The game's screen goes, the room's page is there again.
function stopRiding() {
  room.riding = false;
  app.socket = null; // the room keeps it
  app.connection = "offline";
  endGame();
}

/// Out of the race (finished or not), to the room for the next one.
export function backToRoom() {
  act(encode_room_quit_race());
  room.left = room.seed;
  stopRiding();
  render();
}

// ---- Leaving ---------------------------------------------------------------------

function sayGoodbye(ws) {
  if (ws.readyState === WebSocket.OPEN) ws.send(encode_room_leave());
  ws.close();
}

/// Out of the room because we want to (another page was opened).
export function leaveRoom() {
  if (!pageOpen("race")) message = ""; // it has been read
  if (!room) return;
  const { socket } = room;
  room = null;
  leaveFullscreen(); // "Ready" had asked for it
  saveToken(null);
  if (socket) sayGoodbye(socket);
}

/// Out of the room for another reason: back on the Race page (the featured
/// race's: the Featured page), which says why.
function endRoom(why) {
  const socket = room.socket;
  const featuredRoom = room.view?.featured_race !== undefined;
  if (room.riding) stopRiding();
  leaveFullscreen();
  room = null;
  saveToken(null);
  socket?.close();
  const text = WHY[why] ?? WHY.lost;
  if (featuredRoom) featuredMessage(text);
  else message = text;
  if (pageOpen("room")) closePage(featuredRoom ? "featured" : "race");
  else render();
  tvEnded(why === "lost" || why === "unreachable");
}

/// The room page opens, from a link, the list or a reload (or we made the
/// race and are in it already).
export function refreshRoom() {
  refreshFeatured(); // a seat in the featured race
  const code = codeIn(location.hash);
  if (code && room?.code === code) return render();
  if (code) return enterRoom(code);
  message = WHY.no_such_race;
  closePage("race");
}

/// The code in what somebody typed or pasted: the code itself, or a link.
function codeIn(text) {
  return clean_race_code(/race=([^&]*)/.exec(text)?.[1] ?? text);
}

// ---- The Race page ---------------------------------------------------------------

/// Shows the Race page and gets the open races.
export async function refreshRaces() {
  render();
  let races = null;
  if (!options.forceOffline) {
    try {
      const res = await fetch("races", { cache: "no-store" });
      if (res.ok) races = await res.json();
    } catch {}
  }
  $("races").replaceChildren(...(races ?? []).map(raceRow));
  $("races-note").textContent = !races ? WHY.unreachable
    : races.length ? "" : "None right now: create one and share its link.";
}

/// Who made it, how long it is, who is in: a tap joins
/// (during a race: spectates it).
function raceRow(race) {
  const full = race.players >= race.max_players;
  const button = document.createElement("button");
  button.type = "button";
  button.className = "race-row";
  button.disabled = full;
  const who = document.createElement("span");
  who.className = "board-who";
  const name = document.createElement("b");
  name.textContent = race.creator.name ?? nameFor(race.creator.id);
  const length = document.createElement("small");
  length.textContent = raceLength(race.laps, race.lap_km);
  who.append(name, length);
  const players = document.createElement("span");
  players.className = "board-main";
  players.textContent = full ? "Full" : `${race.racing ? "Spectate · " : ""}${race.players}/${race.max_players}`;
  button.append(who, players);
  button.addEventListener("click", () => {
    if (race.racing) getReady(); // straight onto the game's screen
    openPage("room", `race=${race.code}`);
  });
  const li = document.createElement("li");
  li.append(button);
  return li;
}

function joinTyped(e) {
  e.preventDefault();
  const code = codeIn($("race-code").value);
  if (!code) {
    message = "A race's code is 4 letters and digits, like K7QM.";
    return render();
  }
  $("race-code").value = "";
  openPage("room", `race=${code}`);
}

// ---- The room page ---------------------------------------------------------------

function render() {
  $("race-msg").textContent = message;
  $("race-create").disabled = room !== null;
  $("race-create").textContent = room ? "Creating…" : "Create a race";
  const view = room?.view;
  $("room-body").hidden = !view;
  const featured = view?.featured_race !== undefined;
  $("room-kind").textContent = featured ? "Featured race" : "Race";
  $("room-code").textContent = featured ? "" : room?.code ?? "";
  if (!view) {
    $("room-note").textContent = room ? "Joining…" : "";
    return;
  }
  if (featured) return renderFeatured(view);
  for (const id of ["room-settings", "room-ready", "room-yes", "room-spectate"]) $(id).hidden = false;
  const creator = view.creator === room.me;
  const connected = room.socket !== null;
  showSettings(view, creator && connected);
  const bots = view.bots_riding;
  $("room-members").replaceChildren(
    ...view.members.map((m) => memberRow(m, view, creator && connected)),
    ...(bots ? [botsRow(bots, view.bot_level)] : []),
  );
  const me = whoAmI();
  // The creator is ready by pressing Start: they ride or spectate.
  const choice = me?.sits_out ? "room-spectate" : me?.ready || creator ? "room-yes" : "room-wait";
  $("room-wait").hidden = creator;
  $("room-yes").textContent = creator ? "Ride" : "Ready";
  for (const button of $("room-ready").children) {
    button.setAttribute("aria-pressed", String(button.id === choice));
    button.disabled = !connected;
  }
  $("room-start").hidden = !creator;
  $("room-start").disabled = !connected || !view.can_start;
  $("room-note").textContent = roomNote(view, creator, connected);
}

/// The featured race's room: who rides (those with a seat), the AI horses in
/// the other places, when it starts. A seat rides or watches; no Ready, no Start.
function renderFeatured(view) {
  const connected = room.socket !== null;
  const seated = mySeat() === view.featured_race;
  const riders = view.members.filter((m) => !m.sits_out);
  const watching = view.members.length - riders.length;
  $("room-settings").hidden = true;
  $("room-length").textContent = raceLength(view.laps, view.lap_km);
  const horses = Math.max(0, featured_horses() - riders.length);
  $("room-members").replaceChildren(
    ...riders.map((m) => memberRow(m, view, false)),
    ...(horses ? [botsRow(horses, "AI")] : []),
    ...(watching ? [watchingRow(watching)] : []),
  );
  const me = whoAmI();
  // With a seat you may watch instead, and ride again.
  const mayRide = seated || (me && !me.sits_out);
  $("room-wait").hidden = true;
  $("room-yes").hidden = !mayRide;
  $("room-yes").textContent = "Ride";
  $("room-spectate").hidden = !mayRide;
  $("room-ready").hidden = !mayRide;
  for (const button of $("room-ready").children) {
    const on = button.id === (me?.sits_out ? "room-spectate" : "room-yes");
    button.setAttribute("aria-pressed", String(on));
    button.disabled = !connected;
  }
  $("room-start").hidden = true;
  $("room-note").textContent = featuredNote(view, connected, me && !me.sits_out);
}

function featuredNote(view, connected, riding) {
  if (!connected) return room.updating ? UPDATING_MESSAGE : "Connection lost: reconnecting…";
  if (view.racing_lap) return `On now: lap ${view.racing_lap} of ${view.racing_laps}.`;
  const left = view.starts_at_ms - serverNow();
  const when = left > 0 ? `Starts at ${clock(view.starts_at_ms)}, in ${countdown(left)}.` : "Starting…";
  return `${when} ${riding ? "You ride: stay on this page." : "You watch it from the start."}`;
}

function watchingRow(n) {
  const li = document.createElement("li");
  li.className = "bots";
  li.textContent = `👁 ${n} watching`;
  return li;
}

/// What everyone is waiting for.
function roomNote(view, creator, connected) {
  if (!connected) return room.updating ? UPDATING_MESSAGE : "Connection lost: reconnecting…";
  if (view.updating && view.racing_lap) {
    return `The server updates once this race is over (lap ${view.racing_lap} of ${view.racing_laps}).`;
  }
  if (view.updating) return "The server is about to update: races start again in a moment.";
  if (view.racing_lap) {
    return `A race is on (lap ${view.racing_lap} of ${view.racing_laps}): you can ride in the next one, or spectate.`;
  }
  const waiting = view.members.filter((m) => !m.ready && !m.sits_out && m.id !== view.creator);
  if (waiting.length) return waitingFor(waiting.map((m) => (m.id === room.me ? "you" : memberName(m))));
  if (view.members.every((m) => m.sits_out)) return "Everyone spectates: somebody has to ride.";
  if (!creator) return "Everyone is ready: waiting for the creator to start.";
  return view.members.length > 1 ? "Everyone is ready!" : "Share the link, or race the bots alone.";
}

function showSettings(view, mayChange) {
  const values = { laps: view.laps, km: view.lap_km, bots: view.bots, level: view.bot_level };
  for (const [id, value] of Object.entries(values)) {
    $(`room-${id}`).value = String(value);
    $(`room-${id}`).disabled = !mayChange;
  }
  $("room-private").checked = view.private;
  $("room-private").disabled = !mayChange;
  $("room-length").textContent = raceLength(view.laps, view.lap_km);
}

const memberName = (m) => m.name ?? nameFor(m.id);

/// Name, what they are up to, and (for the creator) ✕ to remove them.
function memberRow(m, view, mayRemove) {
  const li = document.createElement("li");
  li.classList.toggle("mine", m.id === room.me);
  const name = document.createElement("b");
  name.className = "member-name";
  name.textContent = memberName(m) + (m.id === room.me ? " (you)" : "");
  const state = document.createElement("span");
  state.className = "member-state";
  if (m.away) state.textContent = "Reconnecting…";
  else if (view.featured_race !== undefined) state.textContent = m.racing ? "🏇 Racing" : "🏇 Rides";
  else if (m.racing && !view.racing_lap) state.textContent = "At the results";
  else if (m.racing) state.textContent = m.spectating ? "👁 Spectating" : "🏇 Racing";
  else if (m.sits_out) state.textContent = m.id === view.creator ? "👑 Spectating" : "👁 Spectating";
  else if (m.id === view.creator) state.textContent = "👑 Starts the race";
  else {
    state.textContent = m.ready ? "✔ Ready" : "Wait for me";
    state.classList.toggle("ready", m.ready);
  }
  li.append(name, state);
  if (mayRemove && m.id !== room.me) {
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "member-remove";
    remove.textContent = "✕";
    remove.setAttribute("aria-label", `Remove ${memberName(m)}`);
    remove.addEventListener("click", () => act(encode_room_remove(m.id)));
    li.append(remove);
  }
  return li;
}

function botsRow(bots, level) {
  const li = document.createElement("li");
  li.className = "bots";
  li.textContent = level === "AI"
    ? `+ ${bots} AI ${bots === 1 ? "horse" : "horses"}`
    : `+ ${bots} ${level} ${bots === 1 ? "bot" : "bots"}`;
  return li;
}

function act(bytes) {
  room?.socket?.send(bytes);
}

/// The creator changed something; what the server makes of it comes back.
function sendSettings() {
  const number = (id) => Number($(id).value);
  act(encode_room_settings(
    number("room-laps"), number("room-km"), number("room-bots"), $("room-level").value, $("room-private").checked,
  ));
}

/// The phone's own share sheet, else the link is copied.
async function share() {
  const url = `${location.origin}${location.pathname}#race=${room.code}`;
  if (coarsePointer.matches && navigator.share) {
    navigator.share({ title: "Globe Gallop", text: `Race me! Code ${room.code}`, url }).catch(() => {});
    return;
  }
  try {
    await navigator.clipboard.writeText(url);
    $("room-share").textContent = "Link copied";
  } catch {
    // Not allowed (a page without HTTPS): the address bar has the same link.
    $("room-share").textContent = "Copy the address";
  }
  setTimeout(() => ($("room-share").textContent = "Share link"), 2000);
}

export function setupRoom() {
  $("race-create").addEventListener("click", () => enterRoom(null));
  $("race-form").addEventListener("submit", joinTyped);
  for (const id of ["room-laps", "room-km", "room-bots", "room-level", "room-private"]) {
    $(id).addEventListener("change", sendSettings);
  }
  $("room-wait").addEventListener("click", () => {
    leaveFullscreen();
    act(encode_room_ready(false));
  });
  $("room-yes").addEventListener("click", () => {
    getReady();
    const featured = room?.view?.featured_race !== undefined;
    act(featured || whoAmI()?.id === room?.view?.creator ? encode_room_sit_out(false) : encode_room_ready(true));
  });
  $("room-spectate").addEventListener("click", () => {
    getReady();
    if (room) room.left = undefined; // into the race on now, even if we left it
    act(encode_room_sit_out(true));
  });
  $("room-start").addEventListener("click", () => {
    getReady();
    act(encode_room_start());
  });
  $("room-share").addEventListener("click", share);
  setInterval(() => {
    if (pageOpen("race") && !app.started && !document.hidden) refreshRaces();
  }, LIST_EVERY_MS);
  // The featured race's countdown.
  setInterval(() => {
    if (pageOpen("room") && room?.view?.featured_race !== undefined && !app.started && !document.hidden) render();
  }, 1000);
}
