// The frame loop: fixed game ticks (inputs in, messages to the server),
// then a frame drawn between ticks, with sounds, HUD, riding tips and the
// watch bar. A frame that throws is shown on screen.

import { panic_message } from "../pkg/gallop_shared.js";
import { app, $, options, portraitPhone } from "./app.js";
import { BRAKE, JUMP } from "./input.js";
import { kickTargetOn } from "./overlay.js";
import { parseRiders, parseOrbs, parseEntities } from "./parse.js";
import { send } from "./connection.js";
import { softAt, rainAt, announceRegion, announceHazards, hazardSounds } from "./world.js";
import { handleEvents, actionSounds } from "./events.js";
import { updateHud, noteStreak, displayName } from "./hud.js";
import { updateWatchBar } from "./watch.js";
import { quitOpen } from "./quit.js";
import { replayFrame, replaySpeed } from "./replay.js";
import { Pacer } from "./pace.js";

// Riders in view worth at least this many points get the bounty star.
const BOUNTY_MARK_MIN = 100;
// Riding tips look this far ahead for rocks, pads / ramps and cliffs (m).
const TIP_ROCK_AHEAD = 30;
const TIP_BONUS_AHEAD = 40;

// Behind the menu nothing moves but a few orbs: this many frames a second
// save battery and leave the machine to others.
const MENU_FPS = 15;

let accumulator = 0; // game time not yet ticked (s)
let lastTime = performance.now();
let lastFrame = 0; // when a frame was last drawn
const pacer = new Pacer(); // the frame cap on fast screens (pace.js)

/// A ride starts: no catching up on time spent in the lobby.
export function resetClock() {
  lastTime = performance.now();
  accumulator = 0;
  app.renderer.quality.rideStarts();
}

export function startLoop() {
  addEventListener("error", (e) => reportError(e.error ?? e.message));
  addEventListener("unhandledrejection", (e) => reportError(e.reason));
  $("error").addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    $("error").hidden = true;
  });
  requestAnimationFrame(frame);
}

function frame(now) {
  requestAnimationFrame(frame);
  if (!pacer.refresh(now)) return;
  if (app.unseen || restingInMenu(now)) return;
  lastFrame = now;
  try {
    runFrame(now);
  } catch (err) {
    reportError(err);
  }
}

/// Skip this frame? Only behind the menu, once the world is built, and not
/// when the canvas was just cleared. (4 ms early counts: screens aren't
/// exactly on time.)
function restingInMenu(now) {
  const { renderer } = app;
  return !app.started && !renderer.covered && !renderer.stale && now - lastFrame < 1000 / MENU_FPS - 4;
}

function runFrame(now) {
  const took = now - lastTime;
  const elapsed = Math.min(took / 1000, 0.25); // avoid catch-up storms
  lastTime = now;
  if (app.replay) replayFrame();
  const passed = elapsed * tick(elapsed, now); // game time (s)
  if (passed > 0) app.renderer.paced(took);
  const game = app.game;
  const dt = 1 / game.tick_rate;

  const riders = parseRiders(game.riders(now, Math.min(1, accumulator / dt)), game.rider_stride);
  const me = riders[0];
  if (fpsEl) noteBackward(me, now);
  noteStreak();
  const events = game.take_events();
  if (events.length) handleEvents(events, riders);
  actionSounds(riders, now);
  const rain = rainAt(me.s);
  updateSound(riders, rain, passed);
  announceRegion(me.s);
  announceHazards(me.s);
  const entities = parseEntities(game.entities());
  hazardSounds(entities, me);
  updateButtons();
  app.renderer.draw({
    me,
    riders,
    bounty: bountyTarget(riders),
    wake: game.player_mounted ? game.player_wake : 0,
    boosted: game.player_boosted,
    orbs: parseOrbs(game.orbs()),
    entities,
    rain,
    nameOf: displayName,
    isBot: (id) => game.rider_is_bot(id),
    watching: app.watchMode,
    playing: app.started,
    steer: app.started && !app.watchMode ? app.input.steer() : null,
    broadcast: options.tv && app.started, // airace.fun's cameras up high (M30 E3)
  }, passed);
  updateHud(now);
  if (app.started && !app.watchMode && !app.race) app.tips.update(now, tipState(riders, now));
  if (app.watchMode) updateWatchBar();
  countFrame(now);
}

/// Runs the game ticks due (reading input for each); returns how fast the
/// game runs now: 1, 0 while it stands still, a past race watched again up
/// to 4 (replay.js). Online, the server keeps simulating even if this
/// tab is hidden or the phone is rotated; we just stop sending inputs.
/// Offline, the game also pauses while the settings or the quit question
/// are open.
function tick(elapsed, now) {
  const game = app.game;
  const dt = 1 / game.tick_rate;
  const paused = (app.settings.isOpen || quitOpen()) && !game.is_online;
  const canPlay = app.started && app.connection !== "lost" && !portraitPhone.matches && !document.hidden && !paused;
  const speed = !canPlay ? 0 : app.replay ? replaySpeed() : 1;
  if (speed === 0) return 0;
  if (game.take_skipped()) accumulator = 0; // stood still: the server rode on without us
  else accumulator += elapsed * speed * game.pace; // online, a bit faster or slower (M38)
  while (accumulator >= dt) {
    const { steer, buttons } = app.input.read();
    if (!app.watchMode) noteForTips(steer, buttons);
    send(game.step(steer, buttons, now));
    accumulator -= dt;
  }
  return speed;
}

/// Hooves, wind, rain, the slipstream hum.
function updateSound(riders, rain, elapsed) {
  const { game, sound } = app;
  sound.rain = rain;
  sound.wake = game.player_mounted && !app.watchMode ? game.player_wake : 0;
  sound.tow = game.player_mounted ? game.player_tow : 0;
  sound.update(riders, elapsed, softAt);
}

/// The action buttons: lit when they would work.
function updateButtons() {
  const game = app.game;
  app.input.update({
    canKick: game.player_can_kick,
    canJump: game.player_can_jump,
    spell: game.player_spell ?? null,
    canCast: game.player_can_cast,
    braking: game.player_mounted && game.player_brake > 0,
  });
}

/// The rider in view most worth unseating (bounty star), or null (a race
/// has no points). The same object each frame (less garbage).
const bounty = { id: 0, value: 0 };
function bountyTarget(riders) {
  if (app.race) return null;
  let best = null;
  for (let i = 1; i < riders.length; i++) {
    const r = riders[i];
    if (r.mounted && r.streak >= BOUNTY_MARK_MIN && (!best || r.streak > best.streak)) best = r;
  }
  if (!best) return null;
  bounty.id = best.id;
  bounty.value = app.game.unseat_value(best.streak);
  return bounty;
}

// ---- Riding tips (tips.js) ---------------------------------------------------

let spellSince = 0; // when the held spell was picked up (0: none held)

/// What the player did this tick that a tip teaches.
function noteForTips(steer, buttons) {
  const { game, tips } = app;
  if (steer < 0) tips.did("left");
  if (steer > 0) tips.did("right");
  if (buttons & BRAKE) tips.did("brake");
  if (buttons & JUMP && game.player_mounted && game.player_can_jump) tips.did("jump");
}

/// The moment, as the tips see it (see Tips.update).
function tipState(riders, now) {
  const { game, world } = app;
  const me = riders[0];
  const far = Math.max(TIP_ROCK_AHEAD, TIP_BONUS_AHEAD);
  let rockAhead = false;
  let bonusAhead = false;
  for (const { kind, s, xMin: x0, xMax: x1 } of world.road.between("obstacles", me.s, me.s + far)) {
    if (kind === 1) continue; // mud
    const d = s - me.s;
    if (d < 0) continue;
    if (kind === 0 && d < TIP_ROCK_AHEAD && me.x > x0 - 1 && me.x < x1 + 1) rockAhead = true;
    if (kind >= 2 && d < TIP_BONUS_AHEAD && me.x > x0 - 3 && me.x < x1 + 3) bonusAhead = true;
  }
  const cliffAhead = world.road
    .between("cliffs", me.s, me.s + TIP_BONUS_AHEAD)
    .some((c) => c.s >= me.s && c.s - me.s < TIP_BONUS_AHEAD);
  const spell = game.player_spell;
  if (!spell) spellSince = 0;
  else if (!spellSince) spellSince = now;
  const zone = world.kickZone;
  return {
    mounted: game.player_mounted,
    rideTime: (now - app.rideStartedAt) / 1000,
    kickTarget: kickTargetOn(-1, me, riders, zone) || kickTargetOn(1, me, riders, zone),
    canKick: game.player_can_kick,
    rockAhead,
    spellHeld: spellSince ? (now - spellSince) / 1000 : 0,
    drafting: game.player_mounted && game.player_wake > 0,
    bonusAhead,
    cliffAhead,
  };
}

// ---- FPS (?debug) and errors ---------------------------------------------------

const fpsEl = options.debug
  ? Object.assign(document.body.appendChild(document.createElement("div")), {
      style: "position:fixed;right:8px;bottom:8px;font:12px monospace;color:#fff;text-shadow:0 1px 2px #000",
    })
  : null;
let fpsFrames = 0;
let fpsSince = performance.now();

/// ?debug: frames where our own rider is drawn further back along the road
/// than the frame before (mounted, riding, not a jump to elsewhere), each
/// logged with the last correction from the server: does a big correction
/// eased away (shared/src/net.rs on_snapshot) pull the picture back?
const backward = { last: null, count: 0, worst: 0 };
const BACK_MIN = 0.001; // m: less is rounding
const BACK_JUMP = 50; // m: more is a respawn or a new rider, not a step back
function noteBackward(me, now) {
  const last = backward.last;
  backward.last = { id: me.id, s: me.s, mounted: me.mounted };
  if (!last || !app.started || app.watchMode || last.id !== me.id || !last.mounted || !me.mounted) return;
  const back = last.s - me.s;
  if (back < BACK_MIN || back > BACK_JUMP) return;
  backward.count++;
  backward.worst = Math.max(backward.worst, back);
  const game = app.game;
  const ago = game.last_correction_at ? `${Math.round(now - game.last_correction_at)} ms ago` : "none yet";
  console.debug(
    `backward frame: ${(back * 100).toFixed(1)} cm at ${me.speed.toFixed(1)} m/s; ` +
      `last correction ${game.last_correction_m.toFixed(2)} m, ${ago}`,
  );
}

function countFrame(now) {
  if (!fpsEl) return;
  fpsFrames++;
  if (now - fpsSince > 500) {
    const cap = pacer.every > 1 ? ` (${Math.round(pacer.hz)} Hz ÷${pacer.every})` : "";
    const game = app.game;
    const behind = game.is_online ? ` · others ${Math.round(game.others_behind_ms(now))} ms back` : "";
    const back = backward.count ? ` · ${backward.count} backward frames (worst ${(backward.worst * 100).toFixed(0)} cm)` : "";
    fpsEl.textContent = `${Math.round((fpsFrames * 1000) / (now - fpsSince))} fps${cap} · ${app.game.nearby} near · sharpness ${app.renderer.ratio.toFixed(2)} · ${app.renderer.look.name}${behind}${back}${app.renderer.chunks.worker ? "" : " · world built in the page"}`;
    fpsFrames = 0;
    fpsSince = now;
  }
}

// A frame that throws is shown on screen (once per message), so a player
// can tell what broke; the next frame tries again.
const reportedErrors = new Set();
function reportError(err) {
  let text = String(err?.stack ?? err).split("\n").slice(0, 4).join("\n");
  let panic = null;
  try {
    panic = panic_message();
  } catch {}
  if (panic) text = `WASM panic: ${panic}\n${text}`;
  if (reportedErrors.has(text)) return;
  reportedErrors.add(text);
  console.error(err);
  const box = $("error");
  box.textContent = `Something went wrong (tap to hide). Please send this to the developer:\n${text}`;
  box.hidden = false;
}
