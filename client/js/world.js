// Which game is running, and the road around the player: soft ground for
// hooves, rain, region and hazard banners, hazard sounds.

import { Game } from "../pkg/gallop_shared.js";
import { RoadData } from "./roaddata.js";
import { app, options, KEYS } from "./app.js";
import { load } from "./storage.js";
import { showFlash } from "./hud.js";

/// A new offline game with bots: the player under their chosen name, or
/// (watching) bots only; with ?race a race on a new track. Returns it with
/// the key of its world (same key, same static world).
export function offlineGame() {
  const racing = options.race && !app.watchMode;
  let seed = options.seed;
  if (racing && !options.fixedSeed) seed = Math.floor(Math.random() * 2 ** 32);
  const game = racing
    ? Game.race(seed, options.race.laps, options.race.km, options.botCount, options.botLevel)
    : new Game(seed, options.botCount, app.watchMode);
  game.set_player_name(app.playerName);
  if (!app.watchMode) game.set_player_progress(Number(load(KEYS.progress)) || 0);
  return { game, key: `${seed}/${game.lap_length}` };
}

/// Plays a new offline game from now on.
export function useOfflineGame() {
  const { game, key } = offlineGame();
  useGame(game, key);
}

/// What the renderer needs to know about the world. The static world
/// itself (road, rocks, bridges, ...) comes stretch by stretch from
/// `road`, as the endless road needs it (M16 D).
export function worldOf(g) {
  return {
    segLen: g.segment_length,
    halfWidth: g.road_half_width,
    rumbleWidth: g.rumble_width,
    kickWindup: g.kick_windup,
    kickDuration: g.kick_duration,
    topSpeed: g.top_speed,
    kickZone: g.kick_zone(),
    hazardNumbers: g.hazard_numbers(),
    stampedeNumbers: g.stampede_numbers(),
    // A race track: how long a lap is and where its line lies (null: the
    // endless road).
    lap: g.lap_length > 0 ? { length: g.lap_length, line: g.race_line } : null,
    road: new RoadData(g),
  };
}

/// Plays `g` from now on; `key` names its world (the seed and lap length).
export function useGame(g, key) {
  app.game = g;
  // Same seed, same static world: the stretches fetched so far stay good.
  app.world.road.game = g;
  if (key !== app.worldKey) {
    app.worldKey = key;
    app.world = worldOf(g);
    app.renderer.setWorld(app.world);
    regionIndex = null;
  }
}

/// Soft ground for hoof sounds: mud, or anywhere in a snow region.
export function softAt(s, x) {
  return app.world.road.regionAt(s).kind === REGION_SNOW || mudAt(s, x);
}

function mudAt(s, x) {
  return app.world.road
    .between("obstacles", s, s)
    .some((o) => o.kind === 1 && s >= o.s && s <= o.s + o.len && x >= o.xMin && x <= o.xMax);
}

// ---- Regions ---------------------------------------------------------------

const REGION_SNOW = 2;
let regionIndex = null;
/// "Entering the Frost Pass" when the player rides into another region (not
/// in a race: the banner is for laps then).
export function announceRegion(s) {
  const i = app.game.region_at(s);
  if (regionIndex !== null && i !== regionIndex && app.started && !app.race) showFlash(`Entering ${app.game.region_name(i)}`, 2.5);
  regionIndex = i;
}

// ---- Hazards ---------------------------------------------------------------

const RAIN_FADE = 60; // m: rain comes and goes over this distance

/// How hard it rains at s (0-1).
export function rainAt(s) {
  let best = 0;
  for (const r of app.world.road.between("rain", s - RAIN_FADE, s + RAIN_FADE)) {
    const d = s - r.s;
    if (d < -RAIN_FADE || d > r.len + RAIN_FADE) continue;
    best = Math.max(best, Math.min(1, (d + RAIN_FADE) / RAIN_FADE, (r.len + RAIN_FADE - d) / RAIN_FADE));
  }
  return best;
}

/// A banner on riding into rain. (Broken bridges and stampedes come with
/// none: user, 2026-12-12, "makes it too easy".)
let wasRaining = false;
export function announceHazards(s) {
  const riding = app.started && !app.watchMode;
  const wet = rainAt(s) >= 1;
  if (wet && !wasRaining && riding) showFlash("Rain! Brake for the bends", 2.0);
  wasRaining = wet;
}

/// Hazards seen coming down: a creak as a tree starts to fall, a crash as
/// it lands, a rumble as rocks come down (sounds at where they are); herds
/// of cattle charging (see `stampedes`).
const hazardSeen = new Map(); // entity id -> phase last seen
export function hazardSounds(entities, me) {
  const sound = app.sound;
  const sites = app.world.road.between("sites", me.s - 400, me.s + 400);
  const live = new Set();
  stampedes(entities, me);
  for (const e of entities) {
    if (e.kind === 0 || e.kind === ENTITY_STAMPEDE) continue;
    live.add(e.id);
    const before = hazardSeen.get(e.id);
    hazardSeen.set(e.id, e.phase);
    const side = sites.find((x) => x.id === e.owner)?.side ?? 1;
    const at = e.kind === 1 ? { id: -1, s: e.s, x: side * 9 } : { id: -1, s: e.s, x: e.x };
    if (before === undefined && e.phase === 0) sound.play(e.kind === 1 ? "creak" : "rockfall", at, me);
    if (before === 0 && e.phase === 1) sound.play(e.kind === 1 ? "treeCrash" : "rock", { ...at, x: e.x }, me);
  }
  for (const id of hazardSeen.keys()) if (!live.has(id)) hazardSeen.delete(id);
}

/// Herds of cattle charging (M23): a drumming rumble with the odd bellow
/// every `HERD_DRUM` s while one runs within hearing (no banner).
const ENTITY_STAMPEDE = 4;
const HERD_DRUM = 1.1; // s between drumming sounds
let drumAt = 0;
function stampedes(entities, me) {
  const now = performance.now() / 1000;
  let nearest = null;
  for (const e of entities) {
    if (e.kind !== ENTITY_STAMPEDE || e.phase !== 0) continue;
    const d = e.s - me.s;
    if (d > -18 && (!nearest || Math.abs(d) < Math.abs(nearest.s - me.s))) nearest = e;
  }
  if (nearest && now - drumAt > HERD_DRUM) {
    drumAt = now;
    app.sound.play("stampede", { id: -1, s: Math.max(nearest.s, me.s), x: nearest.x }, me);
  }
}
