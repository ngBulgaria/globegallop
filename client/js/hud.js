// The HUD: speed bar, km, streak, connection, gaps, the centre banner and
// short flashes, the standings panel (top left), 10 km milestones, and the
// best distance and streak kept on this device.

import { app, $, KEYS, options, shortPhone, UPDATING_MESSAGE } from "./app.js";
import { load, save } from "./storage.js";
import { lookFor } from "./models.js";
import { nameFor } from "./names.js";
import { milestonePassed } from "./milestones.js";
import { formatKm, raceTime, roadDistance, shortName, timeAway } from "./format.js";
import { phoneRows, raceRows, standingLine } from "./parse.js";
import { updateRace } from "./race.js";
import { fadeFeed } from "./feed.js";

/// The speed bar is full at this many times top speed (room for boosts).
const BAR_TOP = 1.35;
/// Show the distance to the nearest riders when nobody is closer than this.
const ALONE_DISTANCE = 200;

const hud = {
  root: $("hud"),
  fill: $("speed-fill"),
  mark: $("speed-mark"),
  label: $("speed-label"),
  gaits: [...$("gaits").children],
  km: $("km"),
  streak: $("streak"),
  speed: $("speed"),
  unseats: $("unseats"),
  unseatsBox: $("unseats-box"),
  best: $("best"),
  net: $("net"),
  drafting: $("drafting"),
  towFill: $("tow-fill"),
  gaps: $("gaps"),
  banner: $("banner"),
  standings: $("standings"),
};
let flash = { text: "", until: 0 };
let lostStreak = 0; // streak you had when you were last knocked off
let lastMountedStreak = 0;

export function setText(el, value) {
  const text = String(value);
  if (el.textContent !== text) el.textContent = text;
}

/// A short message in the centre banner.
export function showFlash(text, seconds = 1.4) {
  flash = { text, until: performance.now() + seconds * 1000 };
}

// ---- Best distance and streak (this device) -----------------------------------

let best = Number(load(KEYS.best)) || 0; // longest distance, metres
let bestStreak = Number(load(KEYS.bestStreak)) || 0;

export function saveBest() {
  save(KEYS.best, Math.round(best));
  save(KEYS.bestStreak, Math.floor(bestStreak));
  // Offline progress stays on this device (online it's the server's).
  if (app.started && !app.game.is_online && !app.watchMode) save(KEYS.progress, Math.round(app.game.player_progress));
}

/// The furthest (metres) and the best streak seen on this device.
export const bests = () => ({ metres: best, streak: bestStreak });

/// Saves the bests every 2 s and on leaving.
export function setupHud() {
  setInterval(saveBest, 2000);
  addEventListener("pagehide", saveBest);
}

// ---- Names -------------------------------------------------------------------

/// A rider's name as shown: their own, or a made-up one; bots get "™"
/// (player names can't contain it, so nobody can pass for a bot). Cut to
/// `max` characters, the "™" always staying.
export function displayName(id, max = Infinity) {
  const name = shortName(app.game.rider_name(id) ?? nameFor(id), max);
  return app.game.rider_is_bot(id) ? `${name}™` : name;
}

/// "You" or the rider's name with their shirt colour, for the kill feed and
/// the standings.
export function riderName(id, max) {
  // In a race you stay "You" while watching the others finish.
  const me = app.race ? id === app.race.me : id === app.game.player_id && !app.watchMode;
  const span = document.createElement("span");
  span.className = "who";
  span.style.setProperty("--shirt", lookFor(id, me, app.game.rider_is_bot(id)).shirt);
  span.textContent = me ? "You" : displayName(id, max);
  return span;
}

// ---- Standings (top left) ---------------------------------------------------

const STANDING_STRIDE = 6; // see Game.standings()
const EACH_WAY = 4; // STANDINGS_EACH_WAY
let standingsAt = 0;

function standingRow(cls, parts) {
  const row = document.createElement("div");
  row.className = cls;
  for (const part of parts) {
    if (typeof part === "string") {
      const span = document.createElement("span");
      span.textContent = part;
      row.append(span);
    } else {
      row.append(part);
    }
  }
  return row;
}

/// The first rider on the road (bots count), then the 4 riders just ahead of
/// you, you, and the 4 just behind (on a phone 2 and 2, see phoneRows):
/// total km, road distance and seconds away at your speed. Nobody is listed
/// twice. Rebuilt 4 times a second.
function updateStandings(now) {
  hud.standings.hidden = !app.started;
  if (!app.started || now - standingsAt < 250) return;
  standingsAt = now;
  if (app.race) {
    hud.standings.replaceChildren(...raceStandings(app.race));
    return;
  }
  const game = app.game;
  const a = game.standings();
  const line = (k) => standingLine(a, k, STANDING_STRIDE);
  const meId = game.player_id;
  const first = line(0);
  // Closest first, as the game gives them.
  const side = (from) => Array.from({ length: EACH_WAY }, (_, k) => line(from + k)).filter(Boolean);
  let near = { ahead: side(1), behind: side(1 + EACH_WAY) };
  if (shortPhone.matches) near = phoneRows(near.ahead, near.behind);
  const rows = first ? [firstRow(first, meId)] : [];
  rows.push(...near.ahead.filter((l) => l.id !== first?.id).reverse().map(aroundRow));
  if (first?.id !== meId) rows.push(standingRow("me", [standingName(meId), km(game.player_progress)]));
  rows.push(...near.behind.map(aroundRow));
  hud.standings.replaceChildren(...rows);
}

/// In a race: the leader and the riders around you by place, how far ahead
/// or behind they are, and the times of those who finished.
function raceStandings(race) {
  const meId = app.game.player_id;
  const here = race.lines.find((l) => l.id === meId)?.s ?? 0;
  return raceRows(race.lines, meId, shortPhone.matches ? 2 : EACH_WAY).map((l) => {
    const away = l.s - here;
    let gap = "";
    if (l.finish !== null) gap = `🏁 ${raceTime(l.finish)}`;
    else if (l.out) gap = "out";
    else if (l.id !== meId) gap = `${away >= 0 ? "+" : "−"}${roadDistance(away)}`;
    const cls = l.id === meId ? "me" : l.place === 1 ? "first" : "";
    return standingRow(cls, [`${l.place}.`, standingName(l.id), standingRow("gap", [gap])]);
  });
}

const km = (metres) => `${formatKm(metres)} km`;

/// Names are cut short here, so the panel stays narrow.
const standingName = (id) => riderName(id, shortPhone.matches ? 8 : 12);

/// The top row: "You are 1st", or who is and how far ahead.
function firstRow(first, meId) {
  if (first.id === meId) {
    const who = app.watchMode ? ["1st", standingName(meId)] : ["You are 1st"];
    return standingRow("first", [...who, km(first.km * 1000)]);
  }
  return standingRow("first", ["1st", standingName(first.id), km(first.km * 1000), gapTag(first)]);
}

/// A rider near you: name, km, and how far ahead or behind.
function aroundRow(l) {
  return standingRow(l.mounted ? "" : "down", [standingName(l.id), km(l.km * 1000), gapTag(l)]);
}

/// "+120 m · 5 s" ahead, "−40 m · 2 s" behind.
function gapTag(l) {
  return standingRow("gap", [`${l.ds >= 0 ? "+" : "−"}${roadDistance(l.ds)} · ${timeAway(l.secs)}`]);
}

// ---- Milestones (M16 C): every 10 km of your total ----------------------------

let unseated = 0; // players you knocked off this ride (bots don't count)
let milestoneFrom = null; // your total km (metres) at the last look; null = not known yet

/// A new ride: the next look learns where you are.
export function resetRide() {
  milestoneFrom = null;
  unseated = 0;
}

const countedUnseats = new Map(); // rider id -> when knocking them off last counted (ms)

/// You knocked `id` off. Counted as the server does for the leaderboard: no
/// bots, and the same player only once in a while.
export function noteUnseat(id) {
  const now = performance.now();
  const last = countedUnseats.get(id) ?? -Infinity;
  if (app.game.rider_is_bot(id) || now - last < app.game.unseat_repeat_s * 1000) return;
  countedUnseats.set(id, now);
  unseated++;
}

/// A banner, a fanfare, and the billboards show your name and the milestone
/// for a minute. Watching others doesn't count.
function checkMilestone(odometer, now) {
  if (!app.started) {
    milestoneFrom = null;
    return;
  }
  const km = milestonePassed(milestoneFrom, odometer);
  milestoneFrom = odometer;
  if (!km || app.race) return;
  showFlash(`🏁 ${km.toLocaleString("en")} km!`, 3);
  app.sound.play("fanfare");
  app.renderer?.billboards.showMilestone(km, app.game.rider_name(app.game.player_id) ?? "", now);
}

// ---- Every frame -------------------------------------------------------------

/// Remembers the streak while in the saddle, for "Streak N lost" after a fall.
export function noteStreak() {
  if (app.game.player_mounted) lastMountedStreak = app.game.player_streak;
  else lostStreak = lastMountedStreak;
}

export function updateHud(now) {
  const game = app.game;
  updateRace(now);
  updateStandings(now);
  const odometer = game.player_progress;
  const streak = game.player_streak;
  if (!app.watchMode) {
    if (odometer > best) best = odometer;
    if (streak > bestStreak) bestStreak = streak;
    checkMilestone(odometer, now);
  }
  app.renderer?.billboards.update(now);
  updateSpeedBar();
  setText(hud.km, formatKm(odometer));
  setText(hud.streak, Math.floor(streak));
  setText(hud.speed, Math.round(game.player_speed * 3.6));
  hud.unseatsBox.hidden = app.watchMode || !game.is_online; // offline there are only bots
  setText(hud.unseats, unseated);
  setText(hud.best, Math.floor(bestStreak));
  updateNet();
  updateGaps();
  fadeFeed(now);
  updateBanner(now);
}

/// Speed bar: full at top speed, the gold end shows boosts beyond it; the
/// gaits; the slipstream badge.
function updateSpeedBar() {
  const game = app.game;
  const top = game.top_speed;
  const speed = game.player_speed;
  const boosted = game.player_boosted;
  const wake = game.player_mounted ? game.player_wake : 0;
  const tow = game.player_mounted ? game.player_tow : 0;
  const slingshot = game.player_slingshot && game.player_mounted;
  // The pump brake: red while it holds you back, a mark at the pace it allows.
  const brake = game.player_mounted ? game.player_brake : 0;
  const braking = !app.watchMode && brake > 0;
  // Bars by transform: the page isn't laid out again for them (M48 C).
  hud.fill.style.transform = `scaleX(${Math.min(1, speed / (top * BAR_TOP)).toFixed(3)})`;
  hud.mark.hidden = !braking;
  if (braking) hud.mark.style.transform = `translateX(${(((1 - brake) / BAR_TOP) * 100).toFixed(1)}%)`;
  hud.root.classList.toggle("boosted", boosted || speed > top * 1.02);
  hud.root.classList.toggle("braking", braking);
  setText(hud.label, braking ? "BRAKING" : slingshot ? "SLINGSHOT" : boosted ? "BOOST" : wake > 0 ? "SLIPSTREAM" : "SPEED");
  const actual = game.player_gait;
  hud.gaits.forEach((el, i) => el.classList.toggle("on", i === actual));
  // Slipstream badge: shown in a wake, or while a charge is waiting (in the
  // air), as bright as the wake is strong; the bar is the tow charge.
  hud.drafting.hidden = !(wake > 0 || tow >= 0.3);
  if (!hud.drafting.hidden) {
    hud.drafting.style.opacity = (0.45 + 0.55 * wake).toFixed(2);
    hud.towFill.style.transform = `scaleX(${tow.toFixed(2)})`;
    hud.drafting.classList.toggle("full", tow >= 1);
  }
}

/// "online · 3 players", "reconnecting…" or "offline".
function updateNet() {
  const connection = app.connection;
  const players = app.game.players;
  setText(hud.net, (connection === "online"
    ? `online · ${players} player${players === 1 ? "" : "s"}`
    : connection === "lost" ? (app.updating ? "updating…" : "reconnecting…") : "offline")
    + (app.watchMode ? " · spectating" : ""));
  hud.net.className = `net ${connection === "online" ? "online" : "offline"}`;
}

/// Alone: how far the nearest riders are.
function updateGaps() {
  const ahead = app.game.gap_ahead;
  const behind = app.game.gap_behind;
  const alone = (ahead ?? Infinity) > ALONE_DISTANCE && (behind ?? Infinity) > ALONE_DISTANCE;
  hud.gaps.hidden = !alone || (ahead === undefined && behind === undefined);
  if (!hud.gaps.hidden) {
    const parts = [];
    if (ahead !== undefined) parts.push(`▲ rider ${Math.round(ahead)} m ahead`);
    if (behind !== undefined) parts.push(`▼ ${Math.round(behind)} m behind`);
    setText(hud.gaps, parts.join(" · "));
  }
}

/// Centre banner: connection trouble, then being down, then short flashes
/// (in airace.fun's frame, tv.js, only the first).
function updateBanner(now) {
  const game = app.game;
  let banner = "";
  if (app.connection === "lost") {
    banner = app.updating ? UPDATING_MESSAGE : "Connection lost, reconnecting…";
  } else if (options.tv) {
    banner = "";
  } else if (app.watchMode) {
    if (!game.player_mounted) banner = `${displayName(game.player_id)} is down!`;
    else if (now < flash.until) banner = flash.text;
  } else if (!game.player_mounted) {
    const left = Math.max(0, game.respawn_after - game.player_down_time);
    const what = game.player_stun > 0 ? "Knocked off!" : "Run to your horse!";
    const lost = lostStreak >= 1 && !app.race ? ` Streak ${Math.floor(lostStreak)} lost.` : "";
    banner = `${what}${lost} ${left.toFixed(1)}`;
  } else if (now < flash.until) {
    banner = flash.text;
  }
  setText(hud.banner, banner);
  hud.banner.hidden = banner === "";
}
