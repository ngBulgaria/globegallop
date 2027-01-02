// Graphics quality levels (M26 A): what each level draws, and the steps
// automatic quality takes through levels and sharpness. Pure, so Node can
// test it (tests/client/).
//
// The Graphics setting is "auto" (the default), "high", "medium" or "low".
// Auto starts touch screens at Medium and the rest at High, and when frames
// are slow it gives up the glow and a little sharpness first, then levels, then the rest
// of the sharpness (quality.js decides when; `ladder` is the order). A chosen
// level stays put: only the sharpness moves, as before levels existed.

export const LOW = 0;
export const MEDIUM = 1;
export const HIGH = 2;

/// The Graphics setting's values, as the settings panel lists them.
export const GRAPHICS = ["auto", "high", "medium", "low"];

/// Who casts real sun shadows (M26 B): nobody (soft blobs only), riders, or
/// everything near the road (riders, cattle, hazards, scenery, boards).
export const SHADOWS_NONE = 0;
export const SHADOWS_RIDERS = 1;
export const SHADOWS_ALL = 2;

/// What each level draws (later parts of M26 add theirs here):
/// tufts: grass tufts and flowers beside the road; dust: how much hoof dust,
/// smoke and fire (share of the most); fall: how much rain, snow and leaves
/// (downfall.js); prints: hoof prints in snow, sand and mud; life: birds and
/// smoke from chimneys (life.js; sails and flags are on every level);
/// drawAhead: m of road drawn ahead (the fog ends there);
/// shadows: who casts real ones, into a shadow map of shadowMap² texels
/// covering shadowRange m either way round a point ahead of the player;
/// clouds: the clouds' shadows drift over the land; mirror: rivers and the
/// wet road mirror the sky, with puddles (M39 C; without it the road only
/// gets darker); glow: bloom, the sun's rays, the region's colour tone and a
/// vignette over the finished picture (glow.js). Rain dims and greys everything and lamps shine on every level.
export const LOOKS = [
  { name: "Low", tufts: false, dust: 0.5, fall: 0.35, prints: false, life: false, drawAhead: 700, shadows: SHADOWS_NONE,
    shadowMap: 0, shadowRange: 0,
    clouds: false, mirror: false, glow: false },
  { name: "Medium", tufts: true, dust: 1, fall: 0.7, prints: true, life: true, drawAhead: 1000,
    shadows: SHADOWS_RIDERS, shadowMap: 1024, shadowRange: 35, clouds: true, mirror: true, glow: false },
  { name: "High", tufts: true, dust: 1, fall: 1, prints: true, life: true, drawAhead: 1000,
    shadows: SHADOWS_ALL, shadowMap: 2048, shadowRange: 50, clouds: true, mirror: true, glow: true },
];

/// Moves `at` (a point: x, y, z) across the sun's rays to the nearest
/// corner of the shadow map's texel grid (`texel` m), so the shadow map's
/// texels stay put on the ground as it follows the player and shadow edges
/// don't shimmer. `u` and `v` are the shadow camera's sideways and up axes
/// (unit vectors). Changes `at` and returns it.
export function snapToTexels(at, u, v, texel) {
  const along = (a) => at.x * a.x + at.y * a.y + at.z * a.z;
  const du = Math.round(along(u) / texel) * texel - along(u);
  const dv = Math.round(along(v) / texel) * texel - along(v);
  at.x += u.x * du + v.x * dv;
  at.y += u.y * du + v.y * dv;
  at.z += u.z * du + v.z * dv;
  return at;
}

/// Does level `look` need the materials' other shaders than level `other`?
/// Real shadows, the clouds' and the mirrored sky are part of them; how big
/// the shadow map is or who casts isn't.
export function shadersDiffer(look, other) {
  return look.clouds !== other.clouds || look.mirror !== other.mirror || look.shadows > SHADOWS_NONE !== other.shadows > SHADOWS_NONE;
}

/// The levels `steps` (see `ladder`) can lead to whose shaders aren't those
/// of `look`, one for each kind: built before the ride, a step doesn't stop
/// the picture for it (M33 D).
export function looksToReady(look, steps) {
  const ready = [look];
  for (const { level } of steps) {
    if (ready.every((l) => shadersDiffer(LOOKS[level], l))) ready.push(LOOKS[level]);
  }
  return ready.slice(1);
}

// Scenery is drawn in its simpler shapes (M39 B) from where a metre is
// SIMPLER_PX pixels tall, as they are true to about a third of a metre:
// 300 m off on a screen 1080 pixels high, nearer on a phone.
const SIMPLER_PX = 3.7;
const SIMPLER_NEAREST = 150; // m, at least and at most
const SIMPLER_FARTHEST = 450;

/// How far off (m) scenery turns simpler in a picture `height` pixels tall
/// with `tanHalf` the tangent of half its angle of view (upright).
export function simplerFrom(height, tanHalf) {
  return Math.min(SIMPLER_FARTHEST, Math.max(SIMPLER_NEAREST, height / (2 * tanHalf * SIMPLER_PX)));
}

/// The level a setting starts at (`touch`: a touch screen).
export function startLevel(setting, touch) {
  if (setting === "high") return HIGH;
  if (setting === "medium") return MEDIUM;
  if (setting === "low") return LOW;
  return touch ? MEDIUM : HIGH;
}

/// The steps automatic quality goes down, best first: [{ level, ratio, glow }]
/// with `ratio` an index into the screen's sharpness steps (`ratios` of
/// them, quality.js ratiosFor) and `glow` whether a level that glows still
/// does. Auto: the start level in full, then without its glow (seven passes
/// over the whole picture, M33 C) and one step less sharp, both at once so the
/// step is sure to be felt (quality.js takes back one that isn't), then each lower level at that sharpness, then Low with
/// the rest. A chosen level: only its sharpness steps.
export function ladder(setting, touch, ratios) {
  const start = startLevel(setting, touch);
  const steps = [];
  if (setting !== "auto") {
    for (let r = 0; r < ratios; r++) steps.push({ level: start, ratio: r, glow: true });
    return steps;
  }
  const second = Math.min(1, ratios - 1);
  steps.push({ level: start, ratio: 0, glow: true });
  if (second > 0 || LOOKS[start].glow) steps.push({ level: start, ratio: second, glow: false });
  for (let level = start - 1; level >= LOW; level--) steps.push({ level, ratio: second, glow: false });
  for (let r = second + 1; r < ratios; r++) steps.push({ level: LOW, ratio: r, glow: false });
  return steps;
}
