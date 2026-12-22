// The connection to the server: the WebSocket and its handshake, reconnecting
// after a drop, falling back to an offline game with bots, and checking in
// the background whether online play is possible again. When the server
// updates it says so (`Updating`) and hands our rider to the next one: we
// reconnect with the same token and ride on.

import { Game, decode_server_msg, encode_hello } from "../pkg/gallop_shared.js";
import { app, $, options, KEYS, UPDATING_MESSAGE } from "./app.js";
import { useGame, useOfflineGame } from "./world.js";
import { showFlash } from "./hud.js";
import { RETRY_MS, UPDATING_MS, joinThroughUpdate } from "./joining.js";
import { updateRequired } from "./updates.js";

const CONNECT_TIMEOUT_MS = 3000;
const RECONNECT_EVERY_MS = 2000;
// After losing the connection this long the server has dropped our rider
// (its grace period), so ride offline instead of waiting.
const GIVE_UP_AFTER_MS = 30000;
// While the server updates it is back within seconds, and the new one keeps
// our rider as long as the grace from when it started: RETRY_MS, UPDATING_MS.
// Background checks whether online play is possible.
const PROBE_UNREACHABLE_MS = 10000;
const PROBE_FULL_MS = 30000;
// Close code: this session continued in another connection (another tab).
export const CLOSE_REPLACED = 4001;
// Close code: nobody did anything for a long time (MAX_IDLE_S).
const CLOSE_IDLE = 4002;
// Game.receive: the server wants a newer client; the server is updating.
const RECEIVE_UPDATE_REQUIRED = 2;
const RECEIVE_UPDATING = 3;
const WS_URL = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws${options.tv ? "?tv" : ""}`;
const OUTDATED_MESSAGE = "This page is out of date: reload it to play online. Riding offline";

let lostSince = 0;
let probeTimer = 0;

// The session token lets a reconnect (or a reload in this tab) pick up the
// same rider while the server still holds it.
function loadSession() {
  try {
    return sessionStorage.getItem(KEYS.session);
  } catch {
    return null;
  }
}
function saveSession(token) {
  try {
    if (token) sessionStorage.setItem(KEYS.session, token);
    else sessionStorage.removeItem(KEYS.session);
  } catch {}
}

/// Sends a message from the Game (an input, a watch pick) if online.
export function send(message) {
  if (app.socket && message.length) app.socket.send(message);
}

/// Closes the connection on purpose (not counted as lost).
export function closeSocket() {
  const ws = app.socket;
  app.socket = null;
  ws?.close();
}

/// From the lobby: joins online (unless ?offline), else rides offline and
/// says why.
export async function joinOrRideOffline() {
  const joined = options.forceOffline ? null : await joinThroughUpdate({
    connect,
    away: serverAway,
    waiting: () => ($("start-msg").textContent = UPDATING_MESSAGE),
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    now: () => performance.now(),
  });
  if (joined?.game) {
    goOnline(joined, "Joined the world!");
  } else if (joined?.outdated) {
    rideOffline(OUTDATED_MESSAGE, 0);
  } else if (options.forceOffline) {
    rideOffline(app.watchMode ? "Spectating bots offline" : options.race ? "Offline race" : "Offline ride", 0);
  } else if (joined?.full) {
    rideOffline("Server full: riding offline with bots", PROBE_FULL_MS);
  } else {
    rideOffline("Server unreachable: riding offline with bots", PROBE_UNREACHABLE_MS);
  }
}

/// Opens a WebSocket, says `hello()` and resolves to what `answer(msg)` makes
/// of the server's reply (null: unreachable). `answer` returns undefined for a
/// message that isn't one, null to leave it unsettled (the page reloads for an
/// update), and something with `stay: true` to keep the connection: then
/// `opened(ws, answer)` runs, later messages go to `onMessage(ws, bytes)` and
/// its end to `onClose(ws, code)`. Any other answer closes it.
export function openSocket({ hello, answer, opened, onMessage, onClose }) {
  return new Promise((resolve) => {
    let settled = false;
    const settle = (value) => {
      if (!settled) {
        settled = true;
        resolve(value);
      }
    };
    let ws;
    try {
      ws = new WebSocket(WS_URL);
    } catch {
      return settle(null);
    }
    ws.binaryType = "arraybuffer";
    let staying = false;
    const timer = setTimeout(() => {
      ws.close();
      settle(null);
    }, CONNECT_TIMEOUT_MS);

    ws.onopen = () => ws.send(hello());
    ws.onerror = () => settle(null);
    ws.onclose = (ev) => {
      clearTimeout(timer);
      settle(null);
      if (staying) onClose(ws, ev.code);
    };
    ws.onmessage = (ev) => {
      const bytes = new Uint8Array(ev.data);
      if (staying) return onMessage(ws, bytes);
      if (settled) return; // answered already, or too late
      const reply = answer(decode_server_msg(bytes));
      if (reply === undefined) return;
      clearTimeout(timer);
      if (reply?.stay) {
        staying = true;
        opened(ws, reply);
      } else if (reply) {
        ws.close();
      }
      if (reply === null) settled = true; // the page reloads: nobody gets an answer
      else settle(reply);
    };
  });
}

/// Joins the endless road, to ride or to watch. Resolves to { game, key },
/// { full: true }, { outdated: true } or null (unreachable).
function connect() {
  return openSocket({
    // A spectator has no rider, so no session to resume.
    hello: () => (app.watchMode
      ? encode_hello(undefined, undefined, "watch")
      : encode_hello(loadSession(), app.playerName, "endless")),
    answer: handshakeAnswer,
    opened: (ws) => (app.socket = ws),
    onMessage: (ws, bytes) => {
      if (app.socket === ws) receive(ws, bytes);
    },
    onClose: (ws, code) => {
      if (app.socket !== ws) return;
      if (code === CLOSE_REPLACED) onReplaced();
      else if (code === CLOSE_IDLE) onIdle();
      else onConnectionLost();
    },
  });
}

/// The server's answer to Hello: { stay, game, key }, { full }, { outdated },
/// null (reloading for an update: nothing to settle), or undefined (not an
/// answer, keep waiting).
function handshakeAnswer(msg) {
  if (msg?.type === "Welcome") {
    if (!msg.spectator) saveSession(msg.session_token);
    const g = Game.online(msg.rider_id, msg.world_seed, msg.tick_rate, msg.spectator);
    g.set_player_name(msg.name);
    return { stay: true, game: g, key: `${msg.world_seed}/${g.lap_length}` };
  }
  if (msg?.type === "ServerFull") return { full: true };
  if (msg?.type === "Updating") return { updating: true };
  if (msg?.type === "UpdateRequired") return updateRequired() ? null : { outdated: true };
  return undefined;
}

/// A message once online: snapshots for the game. An update the server
/// asks for, if reloading can't bring it, ends online play.
function receive(ws, bytes) {
  const got = app.game.receive(bytes, performance.now());
  if (got === RECEIVE_UPDATE_REQUIRED && !updateRequired()) {
    app.socket = null; // so closing it doesn't count as a lost connection
    ws.close();
    rideOffline(OUTDATED_MESSAGE, 0);
  } else if (got === RECEIVE_UPDATING) {
    app.socket = null;
    ws.close();
    app.updating = true; // the banner says so (hud.js)
    onConnectionLost();
  }
}

function onConnectionLost() {
  app.socket = null;
  app.connection = "lost";
  lostSince = performance.now();
  setTimeout(reconnect, app.updating ? RETRY_MS : RECONNECT_EVERY_MS);
}

/// Another tab (a duplicate shares our session) took over the rider.
function onReplaced() {
  app.socket = null;
  saveSession(null);
  rideOffline("Your rider continued in another tab: riding offline", PROBE_UNREACHABLE_MS);
}

/// We did nothing for so long that the server gave our place away. The
/// button to join again shows up after a while.
function onIdle() {
  app.socket = null;
  rideOffline("Nobody seemed to be here: riding offline with bots", PROBE_UNREACHABLE_MS);
}

async function reconnect() {
  if (!app.started || app.connection !== "lost") return; // back in the lobby meanwhile
  const result = await connect();
  if (!app.started) {
    if (result?.game) closeSocket();
    return;
  }
  const giveUp = app.updating ? UPDATING_MS : GIVE_UP_AFTER_MS;
  if (result?.game) {
    goOnline(result, app.updating ? "Updated: ride on!" : "Reconnected!");
  } else if (result?.outdated) {
    rideOffline(OUTDATED_MESSAGE, 0);
  } else if (result?.full) {
    rideOffline("Server full: riding offline with bots", PROBE_FULL_MS);
  } else if (performance.now() - lostSince > giveUp) {
    rideOffline("Server unreachable: riding offline with bots", PROBE_UNREACHABLE_MS);
  } else {
    setTimeout(reconnect, app.updating ? RETRY_MS : RECONNECT_EVERY_MS);
  }
}

function goOnline(joined, message) {
  app.updating = false;
  stopProbing();
  useGame(joined.game, joined.key);
  app.connection = "online";
  showFlash(message, 1.5);
}

/// Plays (or watches) offline with bots and keeps checking whether online
/// play is possible again (every `probeMs`).
function rideOffline(message, probeMs) {
  app.updating = false;
  if (app.game.is_online || app.game.watching !== app.watchMode) useOfflineGame();
  app.connection = "offline";
  if (app.watchMode) message = message.replace(/riding offline with bots/, "spectating bots offline");
  showFlash(message, app.outdated ? 6 : 2.5);
  if (!options.forceOffline && !app.outdated) startProbing(probeMs);
}

/// Back to the lobby: offline, no checks.
export function leaveOnline() {
  closeSocket();
  stopProbing();
  app.connection = "offline";
}

// ---- Background check: can we join? ------------------------------------------
// Uses /healthz rather than the WebSocket, so checking never creates a rider.

/// No server, but the proxy in front of it answers for it (502 and up).
async function serverAway() {
  try {
    const signal = AbortSignal.timeout?.(CONNECT_TIMEOUT_MS);
    return (await fetch("/healthz", { cache: "no-store", signal })).status > 500;
  } catch {
    return false;
  }
}

async function serverHasRoom() {
  try {
    const res = await fetch("/healthz", { cache: "no-store" });
    if (!res.ok) return false;
    const health = await res.json();
    return health.ok && health.players < health.max_players;
  } catch {
    return false;
  }
}

function startProbing(everyMs) {
  stopProbing();
  const probe = async () => {
    if (app.connection !== "offline") return;
    if (await serverHasRoom()) {
      $("join-online").hidden = false;
    } else {
      probeTimer = setTimeout(probe, everyMs);
    }
  };
  probeTimer = setTimeout(probe, everyMs);
}

function stopProbing() {
  clearTimeout(probeTimer);
  $("join-online").hidden = true;
}

/// "Online available — tap to join" while riding offline.
async function joinFromOffline(e) {
  e.preventDefault();
  const button = $("join-online");
  if (button.disabled) return;
  button.disabled = true;
  button.textContent = "Joining…";
  const result = await connect();
  button.disabled = false;
  button.textContent = "Online available — tap to join";
  if (!app.started) {
    // Back in the lobby meanwhile.
    if (result?.game) closeSocket();
    return;
  }
  if (result?.game) {
    goOnline(result, "Joined the world!");
  } else if (result?.outdated) {
    rideOffline(OUTDATED_MESSAGE, 0);
  } else {
    stopProbing();
    startProbing(result?.full ? PROBE_FULL_MS : PROBE_UNREACHABLE_MS);
    showFlash(result?.full ? "Server full, will try again" : "Could not connect, will try again", 2);
  }
}

export function setupConnection() {
  $("join-online").addEventListener("click", joinFromOffline);
}
