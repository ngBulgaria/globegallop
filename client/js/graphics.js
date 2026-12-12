// Graphics quality levels (M26 A): what each level draws, and the steps
// automatic quality takes through levels and sharpness. Pure, so Node can
// test it (tests/client/).
//
// The Graphics setting is "auto" (the default), "high", "medium" or "low".
// Auto starts touch screens at Medium and the rest at High, and when frames
// are slow it gives up a little sharpness first, then levels, then the rest
// of the sharpness (quality.js decides when; `ladder` is the order). A chosen
// level stays put: only the sharpness moves, as before levels existed.

export const LOW = 0;
export const MEDIUM = 1;
export const HIGH = 2;

/// The Graphics setting's values, as the settings panel lists them.
export const GRAPHICS = ["auto", "high", "medium", "low"];

/// What each level draws (later parts of M26 add theirs here):
/// tufts: grass tufts and flowers beside the road; dust: how much hoof dust
/// (share of the most); drawAhead: m of road drawn ahead (the fog ends there).
export const LOOKS = [
  { name: "Low", tufts: false, dust: 0.5, drawAhead: 700 },
  { name: "Medium", tufts: true, dust: 1, drawAhead: 1000 },
  { name: "High", tufts: true, dust: 1, drawAhead: 1000 },
];

/// The level a setting starts at (`touch`: a touch screen).
export function startLevel(setting, touch) {
  if (setting === "high") return HIGH;
  if (setting === "medium") return MEDIUM;
  if (setting === "low") return LOW;
  return touch ? MEDIUM : HIGH;
}

/// The steps automatic quality goes down, best first: [{ level, ratio }]
/// with `ratio` an index into the screen's sharpness steps (`ratios` of
/// them, quality.js ratiosFor). Auto: the start level at full sharpness and
/// one step less, then each lower level at that sharpness, then Low with
/// the rest. A chosen level: only its sharpness steps.
export function ladder(setting, touch, ratios) {
  const start = startLevel(setting, touch);
  const steps = [];
  if (setting !== "auto") {
    for (let r = 0; r < ratios; r++) steps.push({ level: start, ratio: r });
    return steps;
  }
  const second = Math.min(1, ratios - 1);
  steps.push({ level: start, ratio: 0 });
  if (second > 0) steps.push({ level: start, ratio: second });
  for (let level = start - 1; level >= LOW; level--) steps.push({ level, ratio: second });
  for (let r = second + 1; r < ratios; r++) steps.push({ level: LOW, ratio: r });
  return steps;
}
