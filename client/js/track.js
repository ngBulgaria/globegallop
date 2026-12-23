// The endless road (M16 D) as a real 3D path. The shared world only knows
// curvature and height per 5 m segment; integrating the curvature gives a
// heading and a position on the ground plane for every segment boundary.
// The road is integrated one stretch (chunk, 3 km) at a time and the
// stretches are chained end to start, outward from the first one needed
// (the anchor, placed at the origin heading north): only the stretches near
// the camera are kept. Jumping far away (a respawn far off, watching
// someone else) starts afresh from a new anchor; `epoch` counts those, so
// whatever was built from the old positions knows to rebuild. All positions
// here are metres, y up; s is a road position (metres from the start line).
//
// Heading θ: forward is (sin θ, 0, -cos θ) and the rider's right (+x on the
// road) is (cos θ, 0, sin θ). Positive curvature turns right.

// Region palettes (kind 0 steppe, 1 desert, 2 snow, 3 forest, 4 tech city,
// 5 old city, 6 village), sRGB 0-255.
// Every region has every key; neighbours blend over REGION_BLEND metres.
const STEPPE = {
  skyTop: [70, 132, 206],
  skyHorizon: [244, 214, 172],
  fog: [226, 208, 178],
  ridgeFar: [150, 146, 178],
  ridgeNear: [140, 150, 100],
  hill: [150, 158, 92],
  grassA: [148, 168, 80],
  grassB: [124, 150, 66],
  grassDry: [188, 170, 98], // dry patches (M24 B): straw
  verge: [170, 150, 100],
  rumbleA: [238, 232, 216],
  rumbleB: [178, 70, 52],
  road: [190, 156, 112],
  lane: [234, 214, 176],
  checkDark: [40, 34, 30],
  trunk: [96, 64, 40],
  pine: [46, 104, 62],
  leaf: [90, 140, 60],
  bush: [110, 140, 60],
  rock: [148, 140, 128],
  post: [230, 224, 210],
  postTop: [196, 60, 48],
  mud: [96, 66, 38],
  mudShine: [140, 104, 70],
  cliffEdge: [70, 52, 36],
  boulder: [139, 132, 122],
  boulderLight: [180, 173, 162],
  tuft: [176, 170, 86],
  tent: [232, 222, 200],
  tentTrim: [168, 62, 46],
  cactus: [74, 128, 72],
  spire: [170, 110, 74],
  snow: [244, 247, 252],
  snowShade: [196, 210, 230],
  log: [110, 76, 48],
  logEnd: [196, 160, 112],
  // Buildings (towns; every palette has them so borders blend).
  glass: [62, 98, 140],
  glassTop: [150, 192, 224],
  concrete: [178, 178, 174],
  steel: [116, 120, 130],
  neon1: [60, 226, 255],
  neon2: [255, 72, 184],
  lamp: [255, 238, 186],
  window: [255, 190, 104], // the light in lit windows (M39 C)...
  officeLight: [246, 236, 206], // ...and on lit office floors
  plaster: [230, 218, 194],
  plaster2: [216, 178, 134],
  plaster3: [190, 204, 186],
  roofTile: [172, 76, 48],
  stone: [168, 156, 136],
  copper: [92, 158, 128],
  thatch: [198, 164, 94],
  timber: [104, 70, 42],
  barnRed: [158, 48, 38],
  hay: [224, 192, 104],
  fence: [150, 112, 70],
  sail: [238, 230, 212],
};
export const PALETTES = [
  STEPPE,
  {
    // Desert: mud patches become loose sand.
    ...STEPPE,
    skyTop: [54, 116, 204],
    skyHorizon: [252, 224, 168],
    fog: [242, 216, 170],
    ridgeFar: [204, 160, 130],
    ridgeNear: [206, 136, 88],
    hill: [214, 150, 96],
    grassA: [228, 192, 130],
    grassB: [214, 174, 112],
    grassDry: [206, 160, 104], // dry patches (M24 B): rust-red sand
    verge: [222, 184, 126],
    rumbleA: [244, 234, 212],
    rumbleB: [196, 96, 52],
    road: [206, 164, 112],
    lane: [248, 230, 196],
    rock: [184, 128, 90],
    bush: [156, 146, 86],
    trunk: [130, 96, 64],
    mud: [238, 210, 156],
    mudShine: [250, 228, 184],
    cliffEdge: [130, 76, 44],
    boulder: [178, 122, 86],
    boulderLight: [218, 166, 120],
    tuft: [200, 180, 110],
  },
  {
    // Snow: mud patches become snowdrifts.
    ...STEPPE,
    skyTop: [116, 146, 192],
    skyHorizon: [222, 230, 240],
    fog: [226, 232, 242],
    ridgeFar: [176, 186, 212],
    ridgeNear: [214, 222, 236],
    hill: [228, 234, 244],
    grassA: [236, 241, 247],
    grassB: [222, 229, 240],
    grassDry: [204, 216, 236], // dry patches (M24 B): blue-white
    verge: [210, 210, 214],
    rumbleA: [250, 251, 255],
    rumbleB: [70, 112, 172],
    road: [196, 190, 190],
    lane: [244, 246, 250],
    rock: [128, 134, 146],
    pine: [36, 80, 64],
    trunk: [80, 60, 46],
    bush: [170, 184, 196],
    mud: [250, 252, 255],
    mudShine: [206, 220, 238],
    cliffEdge: [96, 106, 126],
    boulder: [118, 126, 140],
    boulderLight: [236, 242, 250],
    post: [250, 250, 250],
    postTop: [60, 110, 180],
  },
  {
    // Forest.
    ...STEPPE,
    skyTop: [78, 138, 188],
    skyHorizon: [214, 226, 194],
    fog: [180, 198, 166],
    ridgeFar: [104, 134, 116],
    ridgeNear: [54, 98, 64],
    hill: [52, 100, 50],
    grassA: [64, 122, 54],
    grassB: [52, 106, 46],
    grassDry: [92, 108, 52], // dry patches (M24 B): olive moss
    verge: [118, 104, 70],
    rumbleA: [232, 228, 212],
    rumbleB: [124, 84, 44],
    road: [152, 120, 84],
    lane: [198, 178, 142],
    leaf: [50, 114, 50],
    pine: [30, 82, 48],
    trunk: [86, 58, 38],
    bush: [62, 120, 52],
    rock: [120, 124, 112],
    mud: [84, 60, 38],
    mudShine: [118, 92, 64],
    cliffEdge: [48, 38, 28],
    boulder: [116, 120, 108],
    boulderLight: [118, 150, 88],
  },
  {
    // Tech city: pavement for grass, dark asphalt, cyan kerbs; mud patches
    // become puddles, boulders concrete blocks.
    ...STEPPE,
    skyTop: [60, 100, 168],
    skyHorizon: [214, 208, 224],
    fog: [196, 198, 214],
    ridgeFar: [140, 146, 172],
    ridgeNear: [118, 124, 146],
    hill: [126, 130, 140],
    grassA: [150, 152, 158],
    grassB: [138, 140, 148],
    grassDry: [140, 142, 150], // dry patches (M24 B): stained pavement
    verge: [104, 106, 114],
    rumbleA: [236, 240, 246],
    rumbleB: [30, 160, 220],
    road: [66, 68, 76],
    lane: [240, 240, 244],
    checkDark: [24, 24, 30],
    leaf: [78, 150, 92],
    bush: [80, 140, 86],
    tuft: [120, 150, 96],
    rock: [138, 140, 148],
    post: [226, 230, 236],
    postTop: [30, 160, 220],
    mud: [52, 56, 68],
    mudShine: [130, 150, 190],
    cliffEdge: [64, 66, 74],
    boulder: [140, 142, 148],
    boulderLight: [196, 198, 204],
  },
  {
    // Old city: stone paving, cobbled road, stone kerbs, iron bollards;
    // mud patches become puddles, boulders fallen masonry.
    ...STEPPE,
    skyTop: [84, 132, 196],
    skyHorizon: [240, 218, 186],
    fog: [222, 206, 184],
    ridgeFar: [160, 150, 170],
    ridgeNear: [150, 140, 116],
    hill: [170, 156, 128],
    grassA: [180, 166, 138],
    grassB: [166, 152, 126],
    grassDry: [160, 146, 120], // dry patches (M24 B): worn paving
    verge: [140, 124, 100],
    rumbleA: [212, 206, 194],
    rumbleB: [118, 108, 98],
    road: [150, 138, 124],
    lane: [216, 206, 188],
    leaf: [96, 140, 70],
    bush: [100, 136, 70],
    rock: [160, 148, 128],
    post: [62, 58, 54],
    postTop: [200, 170, 90],
    mud: [100, 92, 84],
    mudShine: [150, 152, 162],
    boulder: [168, 156, 136],
    boulderLight: [208, 196, 174],
  },
  {
    // Villages: green meadows and a dirt road.
    ...STEPPE,
    skyTop: [76, 140, 214],
    skyHorizon: [236, 226, 190],
    fog: [214, 220, 190],
    ridgeFar: [140, 156, 170],
    ridgeNear: [110, 146, 90],
    hill: [130, 160, 80],
    grassA: [126, 170, 72],
    grassB: [108, 154, 62],
    grassDry: [178, 170, 92], // dry patches (M24 B): hay
    verge: [160, 136, 92],
    rumbleA: [236, 228, 206],
    rumbleB: [140, 100, 60],
    road: [176, 140, 96],
    lane: [222, 202, 162],
    leaf: [84, 150, 60],
    bush: [96, 150, 60],
    tuft: [170, 180, 90],
    postTop: [180, 70, 50],
  },
];
export const DESERT = 1;
export const SNOW = 2;
export const FOREST = 3;
// The light of each region kind (M24 A), in the order of PALETTES: the sun's
// colour (sRGB 0-255) and strength, the sky light's strength (the hemisphere
// light), and how much snow the mountains around wear (0-1). Flat ground gets
// the same light everywhere (FLAT_LIGHT: sun × SUN_UP + sky), as it did with
// one light for all, so the palettes keep their colours; the split between
// sun and sky decides how shaded the sides of things are. The golden sun
// (M26 C): lower (sky.js SUN), so it is stronger to light flat ground as much,
// and each region's sun colour GOLDEN of the way to GOLD.
export const SUN_UP = Math.sin((25 * Math.PI) / 180); // the up part of the sun's direction (sky.js SUN)
export const FLAT_LIGHT = 3.36;
const GOLD = [255, 196, 128];
const GOLDEN = 0.35;
const light = (sun, sky, snowCaps) => ({ sun: mix(sun, GOLD, GOLDEN).map(Math.round),
  sunStrength: (FLAT_LIGHT - sky) / SUN_UP, sky, snowCaps });
export const LIGHTS = [
  light([255, 240, 212], 1.7, 0.35), // steppe
  light([255, 228, 184], 1.5, 0), // desert: warm and bright
  light([226, 236, 255], 1.95, 1), // snow: cool blue
  light([255, 238, 206], 1.9, 0.3), // forest: soft, more shade
  light([230, 236, 255], 1.8, 0.2), // tech city: cooler
  light([255, 230, 192], 1.7, 0.3), // old city
  light([255, 234, 198], 1.7, 0.35), // village
];

/// The light `t` (0-1) of the way from region light a to b.
export function mixLight(a, b, t) {
  if (t <= 0) return a;
  if (t >= 1) return b;
  const n = (from, to) => from + (to - from) * t;
  return { sun: mix(a.sun, b.sun, t), sunStrength: n(a.sunStrength, b.sunStrength), sky: n(a.sky, b.sky),
    snowCaps: n(a.snowCaps, b.snowCaps) };
}

const REGION_BLEND = 200; // m, neighbours' colours blend over this distance
const BLEND_STEPS = 12; // palettes per border (cached)

// Valley walls beside the road, per region: height range (m) at the outer
// edge, and bumpiness.
// `trees`: how wooded the far hills are (M26 D: the tree line on the near
// mountains, sky.js).
const TERRAIN = [
  { low: 4, high: 18, bumps: 2.5, trees: 0.6 }, // steppe: rolling grass
  { low: 6, high: 34, bumps: 4, trees: 0 }, // desert: mesas
  { low: 14, high: 48, bumps: 5, trees: 0.8 }, // snow: mountains
  { low: 8, high: 26, bumps: 3, trees: 1 }, // forest: wooded hills
  { low: 1, high: 4, bumps: 0.3, trees: 0.3 }, // tech city: flat
  { low: 2, high: 10, bumps: 0.8, trees: 0.6 }, // old city: a gentle rise
  { low: 3, high: 16, bumps: 2, trees: 0.8 }, // villages: rolling fields
];
// Gullies and spurs down the valley walls (M26 D): the wall's height varies
// by up to this share along the road, in two sizes (cells of GULLY_WIDE and
// GULLY_NARROW m), more toward the top.
const GULLIES = 0.3;
const GULLY_WIDE = 37;
const GULLY_NARROW = 14;
// The ground's pattern in each region kind (M26 D; render.js draws them):
// beside the road [grass, sand, snow] and on it [dirt, cobbles, asphalt],
// shares adding up to 1.
export const SURFACES = [
  { ground: [1, 0, 0], road: [1, 0, 0] }, // steppe
  { ground: [0, 1, 0], road: [1, 0, 0] }, // desert
  { ground: [0, 0, 1], road: [1, 0, 0] }, // snow
  { ground: [1, 0, 0], road: [1, 0, 0] }, // forest
  { ground: [0.5, 0.5, 0], road: [0, 0, 1] }, // tech city
  { ground: [0.6, 0.4, 0], road: [0, 1, 0] }, // old city
  { ground: [1, 0, 0], road: [0.5, 0.5, 0] }, // villages
];
export const FLAT = 16; // m from the road centre: flat field (riders go to ±15)
export const TERRAIN_EDGE = 130; // m, where the valley walls end
// A river runs under every broken bridge: its bed this deep below the road,
// the water this far below, `RIVER_BANK` m of bank either side of the water.
export const RIVER_DEPTH = 2.6;
export const WATER_DOWN = 1.6;
const RIVER_BANK = 6;
/// On the inside of a bend the ground is drawn together from this share of
/// the way to the bend's centre, and never gets past this one: further out
/// the rows across the road would cross, and the hillside fold over itself.
const SQUEEZE_FROM = 0.45;
const SQUEEZE_TO = 0.9;

export class Track {
  /// world: { segLen, halfWidth, rumbleWidth, hazardNumbers, road (RoadData) }
  constructor(world) {
    this.world = world;
    this.road = world.road;
    this.segLen = world.segLen;
    this.segs = this.road.segs;
    this.chunkLen = this.road.chunkLen;
    this.edge = world.halfWidth + world.rumbleWidth;
    this.deck = world.hazardNumbers?.[4] ?? 12;
    // Lowest the road gets (hills and dips reach 40 m; cliffs climb back).
    this.lowest = -40;
    this.palettes = new Map();
    this.epoch = 0;
    this.reset();
  }

  /// Forgets every stretch; the next one needed becomes the anchor.
  reset() {
    this.parts = new Map(); // chunk index -> { k, start, curves, heights, px, pz, th, rivers }
    this.lo = null; // range of chunk indices held (always contiguous)
    this.hi = null;
    this.rivers = [];
    this.epoch++;
  }

  /// Makes sure the road around s (the camera) is built, dropping stretches
  /// far behind or ahead; a jump beyond the stretches held starts afresh.
  focus(s) {
    const k = this.road.indexOf(s);
    if (this.lo !== null && (k < this.lo - 2 || k > this.hi + 2)) this.reset();
    for (const j of [k - 1, k, k + 1]) this.part(j);
    while (this.lo < k - 2) this.drop(this.lo++);
    while (this.hi > k + 2) this.drop(this.hi--);
  }

  /// How the stretches held are laid out, for another Track to lay its
  /// road out the same (the chunk worker's, M25 D2): { epoch, lo, hi, poses
  /// ([k, x, z, th] where each stretch starts, in the order they were made) }.
  state() {
    const poses = [...this.parts.values()].map((p) => [p.k, p.px[0], p.pz[0], p.th[0]]);
    return { epoch: this.epoch, lo: this.lo, hi: this.hi, poses };
  }

  /// Lays the road out as another Track's `state` says. Each stretch is
  /// integrated from where it starts, as there: the same numbers.
  adopt(state) {
    const parts = new Map();
    for (const [k, x, z, th] of state.poses) {
      const p = this.parts.get(k);
      parts.set(k, p && p.px[0] === x && p.pz[0] === z && p.th[0] === th ? p : this.integrate(k, x, z, th));
    }
    this.parts = parts;
    this.lo = state.lo;
    this.hi = state.hi;
    this.epoch = state.epoch;
    this.rivers = [...parts.values()].flatMap((p) => p.rivers);
  }

  drop(k) {
    this.parts.delete(k);
    this.rivers = [...this.parts.values()].flatMap((p) => p.rivers);
  }

  /// Stretch k, integrated and placed after (or before) the ones held.
  /// Stretches more than two beyond the held ones aren't built: null.
  part(k) {
    let p = this.parts.get(k);
    if (p) return p;
    if (this.lo !== null && (k < this.lo - 2 || k > this.hi + 2)) return null;
    if (this.lo === null) {
      p = this.integrate(k, 0, 0, 0);
      this.lo = this.hi = k;
    } else if (k > this.hi) {
      for (let j = this.hi + 1; j <= k; j++) {
        const prev = this.parts.get(j - 1);
        const n = this.segs;
        p = this.integrate(j, prev.px[n], prev.pz[n], prev.th[n]);
        this.parts.set(j, p);
      }
      this.hi = k;
    } else {
      for (let j = this.lo - 1; j >= k; j--) {
        // Integrate from the origin, then turn and move it so its end
        // meets the next stretch's start.
        const next = this.parts.get(j + 1);
        const local = this.integrate(j, 0, 0, 0);
        const n = this.segs;
        const th = next.th[0] - local.th[n];
        const c = Math.cos(th);
        const sn = Math.sin(th);
        const ex = local.px[n] * c - local.pz[n] * sn;
        const ez = local.px[n] * sn + local.pz[n] * c;
        p = this.integrate(j, next.px[0] - ex, next.pz[0] - ez, th);
        this.parts.set(j, p);
      }
      this.lo = k;
    }
    this.parts.set(k, p);
    this.rivers = [...this.parts.values()].flatMap((q) => q.rivers);
    return p;
  }

  /// Stretch k's path starting at (x, z) heading th (midpoint rule, 4
  /// steps per segment), with its heights and rivers.
  integrate(k, x, z, th) {
    const c = this.road.chunk(k);
    const n = this.segs;
    const px = new Float64Array(n + 1);
    const pz = new Float64Array(n + 1);
    const ths = new Float64Array(n + 1);
    const steps = 4;
    const ds = this.segLen / steps;
    for (let i = 0; i < n; i++) {
      px[i] = x;
      pz[i] = z;
      ths[i] = th;
      const kk = c.curves[i];
      for (let j = 0; j < steps; j++) {
        const mid = th + (kk * ds) / 2;
        x += Math.sin(mid) * ds;
        z -= Math.cos(mid) * ds;
        th += kk * ds;
      }
    }
    px[n] = x;
    pz[n] = z;
    ths[n] = th;
    // Rivers under the broken bridges: the water spans `half` m either side
    // of the hole's middle, the deck `deck` m beyond the hole.
    const rivers = c.bridges.map((b) => ({
      s: b.s, len: b.len, beamMin: b.beamMin, beamMax: b.beamMax, mid: b.s + b.len / 2, half: b.len / 2 + 5,
      deckFrom: b.s - this.deck, deckTo: b.s + b.len + this.deck,
    }));
    return { k, start: c.start, curves: c.curves, heights: c.heights, regions: c.regions, px, pz, th: ths, rivers };
  }

  /// The stretch holding s and the segment in it: { p, i, t (0-1 into the
  /// segment), d (metres into it) }; outside the stretches held, the
  /// nearest end.
  locate(s) {
    let k = this.road.indexOf(s);
    let p = this.part(k);
    if (!p) {
      k = k < this.lo ? this.lo : this.hi;
      p = this.parts.get(k);
      s = k < this.road.indexOf(s) ? p.start + this.chunkLen - 0.001 : p.start;
    }
    const into = s - p.start;
    const i = Math.max(0, Math.min(this.segs - 1, Math.floor(into / this.segLen)));
    const d = into - i * this.segLen;
    return { p, i, d, t: d / this.segLen };
  }

  /// The road at segment boundary `i` (counted from the start line): { x,
  /// z, th, curve (of the segment starting there) }.
  point(i) {
    const k = Math.floor(i / this.segs);
    const p = this.part(k) ?? this.locate(i * this.segLen).p;
    const j = Math.max(0, Math.min(this.segs, i - p.k * this.segs));
    return { x: p.px[j], z: p.pz[j], th: p.th[j], curve: p.curves[Math.min(j, this.segs - 1)] };
  }

  /// The river (bridge) whose banks reach road position s, or null.
  riverAt(s) {
    for (const r of this.rivers) {
      if (Math.abs(s - r.mid) < r.half + RIVER_BANK) return r;
    }
    return null;
  }

  /// How far the ground beside the road dips into a river at s (0-1).
  riverDip(s) {
    const r = this.riverAt(s);
    if (!r) return 0;
    const d = Math.abs(s - r.mid) - r.half;
    return d <= 0 ? 1 : smooth(1 - d / RIVER_BANK);
  }

  // ---- Positions -------------------------------------------------------------

  /// Road height at s, linear between segment starts like the sim.
  roadHeight(s) {
    const { p, i, t } = this.locate(s);
    const a = p.heights[i];
    return a + (p.heights[i + 1] - a) * t;
  }

  /// The road's curvature at s (1/m; positive: turning right).
  curveAt(s) {
    const { p, i } = this.locate(s);
    return p.curves[i];
  }

  /// The same, blended to the next segment's as the bend's push is in the
  /// game (World::curve_at): no steps every 5 m.
  smoothCurve(s) {
    const t = s / this.segLen - Math.floor(s / this.segLen);
    const a = this.curveAt(s);
    return a + (this.curveAt(s + this.segLen) - a) * t;
  }

  /// Road slope (rise per metre) at s, blended from one 5 m segment's to the
  /// next's between their middles (M24 C): for tilting what stands on the
  /// road, which would otherwise jump at every segment.
  smoothSlope(s) {
    const u = s / this.segLen - 0.5;
    const k = Math.floor(u);
    const a = this.roadSlope((k + 0.5) * this.segLen);
    const b = this.roadSlope((k + 1.5) * this.segLen);
    return a + (b - a) * (u - k);
  }

  /// Road slope (rise per metre) at s.
  roadSlope(s) {
    const { p, i } = this.locate(s);
    return (p.heights[i + 1] - p.heights[i]) / this.segLen;
  }

  /// How far right of the road centre the ground `x` m out really lies at
  /// the place `at` (from `locate`): the same, but for the inside of tight
  /// bends (see SQUEEZE_FROM; riders never get that far out).
  squeeze({ p, i, t }, x) {
    const far = Math.abs(x);
    if (far <= FLAT) return x;
    const side = Math.sign(x);
    // Curvature toward this side at the segment's start and end: the tighter
    // of the segments meeting there (stretches start and end straight).
    const before = i > 0 ? side * p.curves[i - 1] : 0;
    const here = side * p.curves[i];
    const after = i + 1 < this.segs ? side * p.curves[i + 1] : 0;
    const start = Math.max(0, before, here);
    const curve = start + (Math.max(0, here, after) - start) * t;
    if (far * curve <= SQUEEZE_FROM) return x;
    const from = SQUEEZE_FROM / curve;
    const over = far - from;
    const room = (SQUEEZE_TO - SQUEEZE_FROM) / curve;
    return side * (from + room * (1 - Math.exp(-over / room)));
  }

  /// The road's height at s with the joints between its 5 m pieces rounded
  /// off (each blended over the pieces around it), for the camera: what
  /// rides on the road stays on `roadHeight` (M33 B).
  smoothHeight(s) {
    const u = s / this.segLen;
    const i = Math.round(u);
    const t = u - i + 0.5;
    const at = (k) => this.roadHeight(k * this.segLen);
    return 0.5 * (1 - t) * (1 - t) * at(i - 1) + (0.75 - (t - 0.5) * (t - 0.5)) * at(i) + 0.5 * t * t * at(i + 1);
  }

  /// A point `lateral` m right of the road centre and `up` m above the
  /// ground at road position s. Writes { x, y, z, th } into `out` and
  /// returns it.
  place(s, lateral, up, out = {}) {
    const at = this.locate(s);
    const { p, i, t, d } = at;
    lateral = this.squeeze(at, lateral);
    // Along the bend from one segment's start to the next's, heading as the
    // road does at both (a Hermite curve). Straight lines between them shook
    // the horse and the view at every joint, 4 a second at a gallop (M33 B).
    const L = this.segLen;
    const t2 = t * t;
    const t3 = t2 * t;
    const to = 3 * t2 - 2 * t3;
    const out0 = (t3 - 2 * t2 + t) * L;
    const in1 = (t3 - t2) * L;
    const a = p.th[i];
    const b = p.th[i + 1];
    let x = p.px[i] + (p.px[i + 1] - p.px[i]) * to + Math.sin(a) * out0 + Math.sin(b) * in1;
    let z = p.pz[i] + (p.pz[i + 1] - p.pz[i]) * to - Math.cos(a) * out0 - Math.cos(b) * in1;
    const th = p.th[i] + p.curves[i] * d;
    x += Math.cos(th) * lateral;
    z += Math.sin(th) * lateral;
    out.x = x;
    out.z = z;
    out.th = th;
    out.y = p.heights[i] + (p.heights[i + 1] - p.heights[i]) * t + up;
    return out;
  }

  // ---- Ground beside the road -----------------------------------------------

  /// Ground height at road position s and lateral offset x: the road's
  /// height, flat across the field, then valley walls rising to the edge.
  groundAt(s, x) {
    x = this.squeeze(this.locate(s), x);
    const ax = Math.abs(x);
    // Beside a bridge the ground drops into the river bed.
    const base = this.roadHeight(s) - (ax >= this.edge - 0.01 && this.rivers.length ? RIVER_DEPTH * this.riverDip(s) : 0);
    if (ax <= FLAT) return base;
    const t = Math.min(1, (ax - FLAT) / (TERRAIN_EDGE - FLAT));
    const rise = Math.pow(t, 1.7);
    const { a, b, u } = this.regionMix(s);
    const ta = TERRAIN[a];
    const tb = TERRAIN[b];
    const low = ta.low + (tb.low - ta.low) * u;
    const high = ta.high + (tb.high - ta.high) * u;
    const bumps = ta.bumps + (tb.bumps - ta.bumps) * u;
    const side = x < 0 ? 0 : 1;
    const wall = low + (high - low) * this.noise1(s, 170, side * 7 + 3);
    const near = Math.min(1, (ax - FLAT) / 25);
    const lumps = (this.noise2(s, x, 23, 19, side + 11) - 0.5) * 2 * bumps * near;
    const gully = (this.noise1(s, GULLY_WIDE, side * 7 + 5) - 0.5) * 1.2 +
      (this.noise1(s, GULLY_NARROW, side * 7 + 6) - 0.5) * 0.8;
    return base + wall * rise * (1 + GULLIES * gully * Math.sqrt(t)) + lumps;
  }

  /// The ground's pattern at road position s (SURFACES, blended at region
  /// borders): `which` is "ground" or "road"; [a, b, c] shares.
  surfaceAt(s, which) {
    const { a, b, u } = this.regionMix(s);
    return mix(SURFACES[a][which], SURFACES[b][which], u);
  }

  /// How wooded the far hills are at road position s (0-1).
  treesAt(s) {
    const { a, b, u } = this.regionMix(s);
    return TERRAIN[a].trees + (TERRAIN[b].trees - TERRAIN[a].trees) * u;
  }

  /// Smooth 1D value noise along the road (0-1), cell `spacing` m.
  noise1(s, spacing, salt) {
    const f = s / spacing;
    const i = Math.floor(f);
    const t = smooth(f - i);
    const a = hash01((i * 31 + salt) | 0);
    const b = hash01(((i + 1) * 31 + salt) | 0);
    return a + (b - a) * t;
  }

  /// Smooth 2D value noise (0-1): `sCell` m along the road, `xCell` m across.
  noise2(s, x, sCell, xCell, salt) {
    const f = s / sCell;
    const g = x / xCell + 1000;
    const i = Math.floor(f);
    const j = Math.floor(g);
    const ts = smooth(f - i);
    const tx = smooth(g - j);
    const v = (ii, jj) => hash01((Math.imul(ii, 7919) + jj * 104729 + salt * 15485863) | 0);
    const a = v(i, j) + (v(i + 1, j) - v(i, j)) * ts;
    const b = v(i, j + 1) + (v(i + 1, j + 1) - v(i, j + 1)) * ts;
    return a + (b - a) * tx;
  }

  // ---- Regions ---------------------------------------------------------------

  /// Region kinds around `s`: blend `u` (0-1) from kind `a` to kind `b`.
  /// Away from a border, a = b and u = 0.
  regionMix(s) {
    const list = this.locate(s).p.regions;
    let n = 0;
    while (n < list.length - 1 && s >= list[n].start + list[n].length) n++;
    const r = list[n];
    const into = s - r.start;
    const half = REGION_BLEND / 2;
    if (into < half && n > 0) return { a: list[n - 1].kind, b: r.kind, u: 0.5 + into / REGION_BLEND };
    const left = r.length - into;
    if (left < half && n < list.length - 1) return { a: r.kind, b: list[n + 1].kind, u: 0.5 - left / REGION_BLEND };
    return { a: r.kind, b: r.kind, u: 0 };
  }

  /// Blended palette at s: { srgb: {name: [r,g,b] 0-255}, lin: {name:
  /// [r,g,b] linear 0-1}, light (as in LIGHTS) }, cached per quantized blend.
  paletteAt(s) {
    const { a, b, u } = this.regionMix(s);
    return this.palette(a, b, Math.round(u * BLEND_STEPS) / BLEND_STEPS);
  }

  palette(a, b, t) {
    const key = t <= 0 ? `${a}` : t >= 1 ? `${b}` : `${a}-${b}-${t}`;
    let p = this.palettes.get(key);
    if (!p) {
      const srgb = mixPalette(PALETTES[a], PALETTES[b], t);
      const lin = {};
      for (const [name, c] of Object.entries(srgb)) lin[name] = c.map(toLinear);
      p = { srgb, lin, light: mixLight(LIGHTS[a], LIGHTS[b], t) };
      this.palettes.set(key, p);
    }
    return p;
  }
}

// ---- Helpers -----------------------------------------------------------------

export function mixPalette(a, b, t) {
  if (t <= 0) return a;
  if (t >= 1) return b;
  const out = {};
  for (const name of Object.keys(a)) out[name] = mix(a[name], b[name], t);
  return out;
}

export function mix(a, b, t) {
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

/// sRGB 0-255 to linear 0-1.
export function toLinear(c) {
  const v = c / 255;
  return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
}

/// s modulo `period`, always in [0, period).
export function wrap(s, period) {
  const r = s % period;
  return r < 0 ? r + period : r;
}

export function hash(i) {
  let h = Math.imul(i | 0, 0x9e3779b1) >>> 0;
  h ^= h >>> 15;
  h = Math.imul(h, 0x85ebca77) >>> 0;
  h ^= h >>> 13;
  return h >>> 0;
}

export function hash01(i) {
  return hash(i) / 4294967296;
}

function smooth(t) {
  return t * t * (3 - 2 * t);
}
