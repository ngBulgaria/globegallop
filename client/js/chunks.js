// The world's static geometry, in chunks of 100 m of road: valley terrain,
// the road with its rumble strips, flat markings (lane dashes, start line,
// mud, cliff lips, bridge planks, rivers), roadside objects (and the broken
// bridges' railings and beams) and their soft shadows, the river under a
// broken bridge, and grass tufts beside the road (nature.js). A chunk is
// built once, in the chunk worker (chunkworker.js, M25 D2: `ChunkBuilder`
// makes plain arrays, the page only wraps them), or where there is none in
// the page a little every frame while it is still far away (a whole one
// would hold up a frame), and kept (up to MAX_CHUNKS);
// each frame only its transform changes. Chunk geometry is stored relative
// to the chunk's first point, so float precision never suffers far from the
// origin. Chunk c covers road positions c × 100 m to (c + 1) × 100 m of the
// endless road (M16 D); when the track lays the road out afresh (a jump far
// away) every chunk is rebuilt.

import * as THREE from "../vendor/three/three.module.js";
import { FLAT, TERRAIN_EDGE, WATER_DOWN, hash, mix, toLinear, wrap } from "./track.js";
import { SHADOW_DIR } from "./sky.js";
import { BOX, FLEX, MeshBuilder, OBJECTS, REGION_SCENERY, ShadowBuilder } from "./scenery.js";
import { buffersOf, compact, freeOnceSent, geoData, toGeometry } from "./geodata.js";
import { FLAGS_GONE, SMOKE_GONE, dropLife, lifeMeshes, lifeShapes } from "./life.js";
import {
  MAX_TUFTS, REGION_TUFTS, TUFT_FAR, TUFT_GONE, TUFT_NEAR, WATER_PERIOD, tuftCount, tuftGeometry, tuftMesh,
} from "./nature.js";

export const CHUNK_SEGS = 20;
/// Billboard size (M16 C; 2026-12-21 "way bigger": was 9 × 4.5 m, 3 m up):
/// face width and height (8:3, billboards.js), how high its bottom edge
/// stands, how far it turns from facing the road toward the riders coming
/// (so it reads on the way up to it), radians, and its legs (across the face).
const BOARD = { w: 16, h: 6, lift: 3.5, turn: 0.45, legs: [-5.5, 0, 5.5] };
const MAX_CHUNKS = 48;
export const BUILD_NOW = 160; // m: chunks closer than this are built at once (unless the picture is covered)
const BUILD_SOON = 500; // m: chunks closer than this get more time a frame
const BUILD_MS = 3; // time a frame for building far chunks, ms...
const BUILD_SOON_MS = 10; // ...for closer ones, and until the first view is complete...
const BUILD_COVERED_MS = 30; // ...and while nobody sees the picture yet
const MAX_ASKED = 2; // chunks the chunk worker is asked for at a time
const SIMPLER_KEEP = 20; // m farther before a chunk's scenery turns simpler again, so it doesn't flicker
const LANE_HALF = 0.12; // m, half a lane dash's width
const DECAL_LIFT = 0.03; // m above the road
const TEX_PERIOD = 600; // m: texture coordinates repeat exactly every 600 m
const CLIFF_SIGNS = [60, 40, 20]; // m before a cliff lip, warning posts on both sides
const PAD_BASE = [0.01, 0.05, 0.16]; // speed pad colours (linear)
const PAD_ARROW = [0.25, 0.9, 1.0];
const WATER = [0.02, 0.09, 0.15]; // river (linear; its glints move: nature.js)
// A worn dirt shoulder this wide (m) runs beside the road (M24 B), then
// fades into the grass by VERGE_TO m from the centre.
const SHOULDER = 1.2;
const VERGE_TO = 12;
const PLANK = [0.3, 0.17, 0.07]; // bridge deck boards, light and dark
const PLANK_DARK = [0.2, 0.1, 0.04];
const TIMBER = [0.16, 0.08, 0.03]; // beams, railings, posts
const DECK_DEPTH = 0.5; // m, thickness of the deck at the broken ends
const RAIL_STEP = 2.5; // m between railing posts
// Terrain columns beyond the road edge (m from the centre), then a skirt
// dropping out of sight so nothing shows under the far edge. Closer up the
// valley walls since M26 D, so their gullies and spurs show.
const COLUMNS = [10, 13, 16, 19.5, 24, 30, 34, 38, 43, 48, 55, 62, 71, 80, 92, 104, 117, TERRAIN_EDGE];
// Shading baked into the colours (M26 D, ambient occlusion: free to draw).
// The ground: darker in hollows (HOLLOW a metre the ground lies below the
// line between its neighbours, at most HOLLOW_MOST), a little lighter on
// crests (RIDGE, at most RIDGE_MOST).
const HOLLOW = 0.1;
const HOLLOW_MOST = 0.35;
const RIDGE = 0.04;
const RIDGE_MOST = 0.1;
// Scenery: FOOT_DARK of the light at an object's foot, full light from
// FOOT_UP of its height up (at most FOOT_MOST m); faces looking down (under
// crowns and eaves) UNDER_DARK.
const FOOT_DARK = 0.55;
const FOOT_UP = 0.4;
const FOOT_MOST = 1.5;
const UNDER_DARK = 0.7;
// Rock outcrops on steep valley walls (M26 D): a try per segment and side,
// OUTCROP_CHANCE of them, between OUTCROP_FROM and OUTCROP_TO m from the
// centre, where the ground rises at least OUTCROP_STEEP m a metre.
const OUTCROP_CHANCE = 0.3;
const OUTCROP_FROM = 34;
const OUTCROP_TO = 112;
const OUTCROP_STEEP = 0.45;

// Real sun shadows (M26 B): what they fall on, and what casts them (on High;
// the graphics level sets Chunks.castShadows).
const SHADED = ["terrain", "road", "decal", "water", "scenery"];
const CASTERS = ["scenery", "billboard"];
// Drawn before the ground (M48 E), which then isn't worked out where it is
// hidden behind them: in town that is much of the picture.
const STANDING = ["scenery", "billboard"];

/// What is in each chunk, as plain arrays (geodata.js): built in the page
/// or in the chunk worker (chunkworker.js, M25 D2), from a `Track` laid out
/// the same in both. No three.js objects here.
export class ChunkBuilder {
  /// world: { segLen, halfWidth, lap (or null) }
  constructor(track, world) {
    this.track = track;
    this.world = world;
    this.span = CHUNK_SEGS * track.segLen;
    this.perStretch = Math.round(track.segs / CHUNK_SEGS); // chunks per stretch of road data
    this.idx = new Map(); // stretch index -> what's on it, by chunk / segment
    // On a race track every lap looks the same (but for the valley walls'
    // bumps): what is picked at random goes by the place on the lap.
    this.lapSegs = world.lap ? Math.round(world.lap.length / track.segLen) : 0;
  }

  /// Forgets what is on stretches far from stretch `here` (indexed again if
  /// needed).
  forget(here) {
    for (const k of this.idx.keys()) {
      if (Math.abs(k - here) > 3) this.idx.delete(k);
    }
  }

  /// The segment where the lap holding segment i starts (0: no laps).
  lapStart(i) {
    return this.lapSegs ? Math.floor(i / this.lapSegs) * this.lapSegs : 0;
  }

  /// Road position s as a place on its lap.
  onLap(s) {
    const { segLen } = this.track;
    return s - this.lapStart(Math.floor(s / segLen)) * segLen;
  }

  /// Does segment i start at the start (and finish) line?
  atLine(i) {
    if (!this.lapSegs) return i === 0;
    return i > 0 && i - this.lapStart(i) === Math.round(this.world.lap.line / this.track.segLen);
  }

  /// Rocks, ramps, mud pieces, speed pads, cliff lips, warning signs, screes
  /// and billboards on stretch k of the road data, by chunk / segment.
  indexStretch(k) {
    const { segLen } = this.world;
    const road = this.track.road.chunk(k);
    const chunkOf = (s) => Math.floor(s / this.span);
    const x = {
      rocks: new Map(),
      signs: new Map(),
      mud: new Map(), // segment -> [{ from, to (0-1 within it), xMin, xMax }]
      ramps: new Map(), // chunk -> [{ s (middle), x }]
      pads: new Map(), // segment of its start -> [{ s, len, xMin, xMax }]
      lips: new Map(), // segment -> [s of the lip in it]
      screes: new Map(), // chunk -> [{ s, side, h }]
      boards: new Map(), // chunk -> [{ slot, s, x }]
    };
    const push = (map, key, v) => {
      if (!map.has(key)) map.set(key, []);
      map.get(key).push(v);
    };
    for (const { kind, s, len, xMin, xMax } of road.obstacles) {
      if (kind === 0) {
        push(x.rocks, chunkOf(s), { s, x: (xMin + xMax) / 2, h: hash(Math.round(this.onLap(s) * 10)) });
      } else if (kind === 2) {
        push(x.pads, Math.floor(s / segLen), { s, len, xMin, xMax });
      } else if (kind === 3) {
        push(x.ramps, chunkOf(s + len / 2), { s: s + len / 2, x: (xMin + xMax) / 2 });
      } else {
        for (let i = Math.floor(s / segLen); i * segLen < s + len; i++) {
          const from = Math.max(0, (s - i * segLen) / segLen);
          const to = Math.min(1, (s + len - i * segLen) / segLen);
          push(x.mud, i, { from, to, xMin, xMax });
        }
      }
    }
    const side = this.world.halfWidth + 1.6;
    // Warning posts before cliffs (none before broken bridges: user,
    // 2026-12-12, no warnings for those).
    for (const { s } of road.cliffs) {
      push(x.lips, Math.floor((s - 0.01) / segLen), s);
      for (const d of CLIFF_SIGNS) {
        for (const sx of [-side, side]) push(x.signs, chunkOf(s - d), { s: s - d, x: sx });
      }
    }
    // Rockfall sites: a scree of rocks on the slope they come from.
    for (const site of road.sites) {
      const h = hash(this.lapSegs ? Math.round(this.onLap(site.s)) : site.id);
      if (site.kind === 1) push(x.screes, chunkOf(site.s + 7), { s: site.s, side: site.side, h });
    }
    for (const bd of road.billboards) push(x.boards, chunkOf(bd.s), bd);
    return x;
  }

  /// What `name` holds for render chunk c.
  inChunk(name, c) {
    return this.lookup(name, c, this.perStretch);
  }

  /// What `name` holds for segment i.
  inSegment(name, i) {
    return this.lookup(name, i, this.track.segs);
  }

  /// Key `key` of `name` (n keys per stretch) from the stretch holding it;
  /// at a stretch's first or last key also from the neighbouring stretch,
  /// as warning posts, screes and mud can reach a little past the stretch
  /// they belong to.
  lookup(name, key, n) {
    const k = Math.floor(key / n);
    const at = key - k * n;
    const own = this.stretch(k)[name].get(key) ?? [];
    const j = at === 0 ? k - 1 : at === n - 1 ? k + 1 : null;
    if (j === null) return own;
    const more = this.stretch(j)[name].get(key);
    return more ? own.concat(more) : own;
  }

  stretch(k) {
    let x = this.idx.get(k);
    if (!x) {
      x = this.indexStretch(k);
      this.idx.set(k, x);
    }
    return x;
  }

  /// The parts of [a, b] (road positions within this chunk's span) that
  /// are on / off a broken bridge's hole: [{ a, b, hole (river or null) }].
  holePieces(a, b) {
    const out = [];
    let at = a;
    for (const r of this.track.rivers) {
      const h0 = Math.max(at, r.s);
      const h1 = Math.min(b, r.s + r.len);
      if (h1 <= h0) continue;
      if (h0 > at) out.push({ a: at, b: h0, hole: null });
      out.push({ a: h0, b: h1, hole: r });
      at = h1;
    }
    if (at < b) out.push({ a: at, b, hole: null });
    return out;
  }

  /// Builds chunk c, pausing (`yield`) between small pieces of work;
  /// returns { c, ox, oz, geos ({ name: GeoData }), tufts ([tuft] or null) }.
  *steps(c) {
    const { track } = this;
    const i0 = c * CHUNK_SEGS;
    const i1 = i0 + CHUNK_SEGS;
    const o = track.point(i0);
    const chunk = { c, ox: o.x, oz: o.z, geos: {}, tufts: null, notes: null };
    const geos = chunk.geos;
    geos.terrain = yield* this.buildTerrain(i0, i1, chunk);
    yield;
    geos.road = this.buildRoad(i0, i1, chunk);
    yield;
    const { decal, water } = this.buildDecals(i0, i1, chunk);
    if (decal) geos.decal = decal;
    if (water) geos.water = water;
    yield;
    const objects = new MeshBuilder();
    const shadows = new ShadowBuilder();
    yield* this.buildScenery(c, i0, i1, chunk, objects, shadows);
    const boards = this.buildBillboards(c, chunk, objects);
    if (boards) geos.billboard = boards;
    if (!objects.empty) geos.scenery = compact(objects.arrays());
    if (objects.notes.length) chunk.notes = objects.notes; // what moves by itself (life.js)
    if (!shadows.empty) geos.shadow = shadows.arrays();
    yield;
    chunk.tufts = this.buildTufts(i0, i1, chunk);
    return chunk;
  }

  /// A point on the ground plane (y not included), relative to the chunk.
  local(chunk, s, lateral, out) {
    this.track.place(s, lateral, 0, out);
    out.x -= chunk.ox;
    out.z -= chunk.oz;
    return out;
  }

  /// The ground either side of the road, out to the valley walls: a grid of
  /// columns across (COLUMNS, then a skirt hanging down at the far edge)
  /// and one row per segment, coloured by region, height and slope. Pauses
  /// now and then (see buildSteps).
  *buildTerrain(i0, i1, chunk) {
    const { track } = this;
    const edge = track.edge;
    // A column at the shoulder's outer edge too, so the dirt strip has its own width.
    const near = edge + SHOULDER < COLUMNS[0] - 0.3 ? [edge, edge + SHOULDER] : [edge];
    const cols = [-(TERRAIN_EDGE + 6), ...COLUMNS.slice().reverse().map((x) => -x), ...near.slice().reverse().map((x) => -x),
      ...near, ...COLUMNS, TERRAIN_EDGE + 6];
    const skirt = track.lowest - 40;
    const rows = i1 - i0 + 1;
    const pos = [];
    const nor = [];
    const col = [];
    const uv = [];
    const surface = [];
    const p = {};
    const s0 = i0 * track.segLen;
    const w = cols.length;
    const grid = yield* this.terrainHeights(i0, rows, cols);
    const inner = cols.map((x) => Math.max(-TERRAIN_EDGE, Math.min(TERRAIN_EDGE, x)));
    for (let r = 0; r < rows; r++) {
      if (r % 5 === 0) yield;
      const s = (i0 + r) * track.segLen;
      const pal = track.paletteAt(s).lin;
      const roadH = track.roadHeight(s);
      const th = track.point(i0 + r).th;
      const v = (wrap(s0, TEX_PERIOD) + (s - s0)) / 6;
      const here = grid[r + 1];
      const at = track.locate(s);
      const out = inner.map((x) => track.squeeze(at, x)); // where the columns really lie
      const ground = track.surfaceAt(s, "ground");
      for (let j = 0; j < w; j++) {
        const x = cols[j];
        const outer = Math.abs(x) > TERRAIN_EDGE;
        const y = outer ? skirt : here[j];
        this.local(chunk, s, outer ? Math.sign(x) * TERRAIN_EDGE : x, p);
        pos.push(p.x, y, p.z);
        // Slopes across (neighbour columns) and along (neighbour rows).
        const jl = Math.max(1, j - 1);
        const jr = Math.min(w - 2, j + 1);
        const across = (here[jr] - here[jl]) / (out[jr] - out[jl] || 1);
        const along = (grid[r + 2][j] - grid[r][j]) / (2 * track.segLen);
        nor.push(...slopeNormal(across, along, th));
        const c = outer ? pal.hill : this.groundColor(pal, s, x, y - roadH, Math.hypot(across, along));
        const light = outer ? 1 : hollowLight(here[jl], here[j], here[jr], out[jl], out[j], out[jr],
          grid[r][j], grid[r + 2][j]);
        col.push(c[0] * light, c[1] * light, c[2] * light);
        uv.push(x / 6, v);
        surface.push(...ground);
      }
    }
    return geometry({ pos, nor, col, uv, surface, index: terrainIndex(rows, w) });
  }

  /// Ground heights at every column, with a row before and after the chunk
  /// for the normals (the skirt columns copy their neighbours here).
  *terrainHeights(i0, rows, cols) {
    const { track } = this;
    const grid = [];
    for (let r = -1; r <= rows; r++) {
      if (r % 8 === 7) yield;
      const s = (i0 + r) * track.segLen;
      grid.push(cols.map((x) => track.groundAt(s, Math.max(-TERRAIN_EDGE, Math.min(TERRAIN_EDGE, x)))));
    }
    return grid;
  }

  /// Grass in patches of two colours, with dry patches tens of metres
  /// across; a worn dirt shoulder by the road fading into the verge; rockier
  /// and hill-coloured higher up (`above` m over the road) and where steep.
  groundColor(pal, s, x, above, steep) {
    const edge = this.track.edge;
    let c = mix(pal.grassA, pal.grassB, this.track.noise2(s, x, 9, 7, 5));
    const dry = this.track.noise2(s, x, 70, 45, 17);
    c = mix(c, pal.grassDry, 0.75 * Math.min(1, Math.max(0, (dry - 0.45) / 0.3)));
    const ax = Math.abs(x);
    const shoulder = edge + SHOULDER;
    if (ax <= shoulder + 0.01) c = mix(c, mix(pal.verge, pal.road, 0.3), 0.85);
    else if (ax < VERGE_TO) c = mix(c, pal.verge, 0.55 * (1 - (ax - shoulder) / (VERGE_TO - shoulder)));
    c = mix(c, pal.hill, Math.min(0.75, Math.max(0, (above - 2) / 24)));
    return mix(c, pal.rock, Math.min(0.55, Math.max(0, (steep - 0.7) / 0.8)));
  }

  /// Road surface and rumble strips (striped every 15 m).
  buildRoad(i0, i1, chunk) {
    const { track, world } = this;
    const hw = world.halfWidth;
    const edge = track.edge;
    const pos = [];
    const nor = [];
    const col = [];
    const uv = [];
    const surface = [];
    const p = {};
    // A row across the road at s within segment i (normal from its slope).
    const row = (i, s) => {
      const at = track.point(i);
      const th = at.th + at.curve * (s - i * track.segLen);
      const slope = track.roadSlope(s);
      const len = Math.hypot(slope, 1);
      return { s, y: track.roadHeight(s), n: [-slope * Math.sin(th) / len, 1 / len, slope * Math.cos(th) / len],
        surface: track.surfaceAt(s, "road") };
    };
    for (let i = i0; i < i1; i++) {
      const s0 = i * track.segLen;
      const pal = track.paletteAt(s0 + 0.5 * track.segLen).lin;
      const stripe = Math.floor(i / 3) % 2 === 0;
      const v0 = wrap(s0, TEX_PERIOD) / 20;
      const road = pal.road.map((v) => Math.min(1, v * 1.08));
      // Over a broken bridge's hole only its beam is left.
      for (const piece of this.holePieces(s0, s0 + track.segLen)) {
        const ra = row(i, piece.a);
        const rb = row(i, piece.b);
        const va = v0 + (piece.a - s0) / 20;
        const vb = v0 + (piece.b - s0) / 20;
        const strips = piece.hole ? [[piece.hole.beamMin, piece.hole.beamMax, road]]
          : [[-edge, -hw, stripe ? pal.rumbleA : pal.rumbleB], [-hw, hw, road],
            [hw, edge, stripe ? pal.rumbleA : pal.rumbleB]];
        for (const [x0, x1, c] of strips) {
          const quad = [[ra, x0], [ra, x1], [rb, x1], [ra, x0], [rb, x1], [rb, x0]];
          for (const [r, x] of quad) {
            this.local(chunk, r.s, x, p);
            pos.push(p.x, r.y, p.z);
            nor.push(...r.n);
            col.push(...c);
            uv.push((x + hw) / (2 * hw), r === ra ? va : vb);
            surface.push(...r.surface);
          }
        }
      }
    }
    return geometry({ pos, nor, col, uv, surface });
  }

  /// Flat markings on the road: lane dashes, the start line, mud, speed pads,
  /// cliff lips; broken bridges' boards and the river below.
  /// Returns { decal, water } geometries (null where there are none).
  buildDecals(i0, i1, chunk) {
    const d = this.decalWriter(chunk);
    const w = this.decalWriter(chunk, Math.floor((i0 * this.track.segLen) / WATER_PERIOD) * WATER_PERIOD);
    const onDeck = this.bridgeDecals(d, w, i0 * this.track.segLen, i1 * this.track.segLen);
    const deckAt = (s) => onDeck.some(([a, b]) => s >= a - 1 && s <= b + 1);
    for (let i = i0; i < i1; i++) this.segmentDecals(d, i, deckAt);
    const water = w.pos.length ? geometry({ ...w, waterAt: w.at }) : null;
    return { decal: d.pos.length ? geometry(d) : null, water };
  }

  /// Flat shapes lying on the road for chunk `chunk`, collected in
  /// pos / nor / col: quad(s0, s1, x0, x1, colour, lift) from s0 to s1
  /// between lateral x0 and x1, and poly([s, x] corners in order, colour,
  /// lift) for any four-cornered shape. With `base` (a road position), also
  /// `at`: each corner's [s - base, x] (water: nature.js).
  decalWriter(chunk, base = null) {
    const { track } = this;
    const out = { pos: [], nor: [], col: [], at: [] };
    const p = {};
    const corner = ([s, x], c, lift) => {
      this.local(chunk, s, x, p);
      const slope = track.roadSlope(s);
      const len = Math.hypot(slope, 1);
      out.pos.push(p.x, track.roadHeight(s) + lift, p.z);
      out.nor.push(-slope * Math.sin(p.th) / len, 1 / len, slope * Math.cos(p.th) / len);
      out.col.push(...c);
      if (base !== null) out.at.push(s - base, x);
    };
    out.poly = ([a, b, cc, dd], c, lift) => {
      for (const at of [a, b, cc, a, cc, dd]) corner(at, c, lift);
    };
    out.quad = (s0, s1, x0, x1, c, lift = DECAL_LIFT) => out.poly([[s0, x0], [s0, x1], [s1, x1], [s1, x0]], c, lift);
    return out;
  }

  /// Broken bridges between c0 and c1: boards across the deck (none over
  /// the hole but the beam's), and the river below, right across the
  /// valley (into `water`). Returns the deck stretches ([from, to]) here.
  bridgeDecals(d, water, c0, c1) {
    const { track } = this;
    const onDeck = [];
    for (const r of track.rivers) {
      const a = Math.max(c0, r.deckFrom);
      const b = Math.min(c1, r.deckTo);
      if (b > a) onDeck.push([a, b]);
      const boards = (s, e, piece, c) => {
        if (piece.hole) d.quad(s, e, r.beamMin, r.beamMax, c, 0.01);
        else d.quad(s, e, -track.edge, track.edge, c, 0.01);
      };
      for (const piece of this.holePieces(a, b)) {
        for (let s = Math.ceil(piece.a); s < piece.b; s++) {
          boards(s, Math.min(piece.b, s + 1), piece, hash(s * 7 + 3) % 3 === 0 ? PLANK_DARK : PLANK);
        }
        if (piece.a < Math.ceil(piece.a)) boards(piece.a, Math.min(piece.b, Math.ceil(piece.a)), piece, PLANK);
      }
      const w0 = Math.max(c0, r.mid - r.half);
      const w1 = Math.min(c1, r.mid + r.half);
      if (w1 > w0) water.quad(w0, w1, -TERRAIN_EDGE, TERRAIN_EDGE, WATER, -WATER_DOWN);
    }
    return onDeck;
  }

  /// Segment i's markings: speed pads, the start line or lane dashes (not
  /// on a bridge deck), mud, cliff lips.
  segmentDecals(d, i, deckAt) {
    const { track, world } = this;
    const hw = world.halfWidth;
    const segLen = track.segLen;
    const s0 = i * segLen;
    const s1 = s0 + segLen;
    const pal = track.paletteAt(s0 + segLen / 2).lin;
    for (const pad of this.inSegment("pads", i)) padDecal(d, pad);
    if (this.atLine(i)) {
      // Checkered start line, two rows of ten.
      const cols = 10;
      for (let r = 0; r < 2; r++) {
        for (let k = 0; k < cols; k++) {
          const x0 = -hw + (2 * hw * k) / cols;
          d.quad(s0 + r * segLen / 2, s0 + (r + 1) * segLen / 2, x0, x0 + (2 * hw) / cols,
            (k + r) % 2 ? pal.checkDark : pal.rumbleA);
        }
      }
    } else if (Math.floor(i / 3) % 2 === 0 && !deckAt(s0) && !deckAt(s1)) {
      for (const u of [-0.5, 0, 0.5]) d.quad(s0, s1, u * hw - LANE_HALF, u * hw + LANE_HALF, pal.lane);
    }
    for (const m of this.inSegment("mud", i)) {
      const a = s0 + m.from * segLen;
      const b = s0 + m.to * segLen;
      const mid = (m.xMin + m.xMax) / 2;
      const half = (m.xMax - m.xMin) / 2;
      d.quad(a, b, m.xMin, m.xMax, pal.mud, DECAL_LIFT + 0.01);
      d.quad(a, b, mid - half * 0.25, mid + half * 0.25, pal.mudShine, DECAL_LIFT + 0.02);
    }
    for (const lip of this.inSegment("lips", i)) {
      d.quad(lip - 0.7, lip, -track.edge, track.edge, pal.cliffEdge, DECAL_LIFT + 0.03);
    }
  }

  /// The timber of broken bridges between road positions c0 and c1: side
  /// beams and railings along the deck (broken off at the hole), the
  /// splintered deck ends, the beam across the hole and posts down to the
  /// river bed.
  buildBridges(c0, c1, chunk, b) {
    const { track } = this;
    const edge = track.edge;
    const p = {};
    // A box `len` m along the road centred at (s, x), `up` m above the road.
    const beam = (s, x, up, w, h, len, color, top = color) => {
      this.local(chunk, s, x, p);
      b.add(BOX, { x: p.x, y: track.roadHeight(s) + up, z: p.z, sx: w, sy: h, sz: len, yaw: -p.th }, color, top);
    };
    for (const r of track.rivers) {
      if (r.deckTo <= c0 || r.deckFrom >= c1) continue;
      for (let s = r.deckFrom; s < r.deckTo - 0.01; s += RAIL_STEP) {
        const mid = s + RAIL_STEP / 2;
        if (mid < c0 || mid >= c1) continue;
        const inHole = s + RAIL_STEP > r.s && s < r.s + r.len;
        for (const side of [-1, 1]) {
          const x = side * (edge + 0.15);
          if (!inHole) {
            beam(mid, x, -0.45, 0.3, 0.9, RAIL_STEP + 0.02, TIMBER); // side beam
            beam(mid, x, 1.05, 0.09, 0.09, RAIL_STEP, TIMBER); // rail
          }
          if (s + RAIL_STEP <= r.s || s >= r.s + r.len) beam(s + 0.06, x, 0.55, 0.13, 1.1, 0.13, TIMBER);
        }
      }
      // The hole: deck ends with splintered boards, the beam, posts.
      const hole = [r.s, r.s + r.len];
      for (const [k, at] of hole.entries()) {
        if (at < c0 || at >= c1) continue;
        const dir = k === 0 ? 1 : -1; // into the hole
        for (const [x0, x1] of [[-edge - 0.3, r.beamMin], [r.beamMax, edge + 0.3]]) {
          beam(at - dir * 0.15, (x0 + x1) / 2, -DECK_DEPTH / 2, x1 - x0, DECK_DEPTH, 0.3, TIMBER, PLANK);
          for (let x = x0 + 0.3; x < x1 - 0.2; x += 0.55) {
            const len = 0.15 + (hash(Math.round(x * 10) + k * 97 + Math.round(at)) % 100) / 100 * 0.8;
            beam(at + dir * len / 2, x, -0.05, 0.45, 0.07, len, PLANK_DARK, PLANK);
          }
        }
        for (const x of [-(edge - 1), edge - 1]) {
          beam(at - dir * 0.4, x, -(WATER_DOWN + 1) / 2 - DECK_DEPTH, 0.5, WATER_DOWN + 1, 0.5, TIMBER);
        }
      }
      const beamMid = r.s + r.len / 2;
      if (beamMid >= c0 && beamMid < c1) {
        beam(beamMid, (r.beamMin + r.beamMax) / 2, -0.2, r.beamMax - r.beamMin, 0.36, r.len + 0.6, TIMBER, PLANK);
      }
    }
  }

  /// Billboard faces for chunk `c` (one textured quad each, for the
  /// billboard material), with their backs and posts added to `b` (the
  /// scenery). Each faces the road, turned toward the riders coming.
  buildBillboards(c, chunk, b) {
    const boards = this.inChunk("boards", c);
    if (!boards.length) return null;
    const { track } = this;
    const pos = [];
    const nor = [];
    const uv = [];
    const p = {};
    const back = [0.16, 0.16, 0.18];
    const steel = [0.32, 0.32, 0.34];
    for (const bd of boards) {
      this.local(chunk, bd.s, bd.x, p);
      const side = Math.sign(bd.x);
      const fx = Math.sin(p.th);
      const fz = -Math.cos(p.th); // along the road
      const rx = Math.cos(p.th);
      const rz = Math.sin(p.th); // right of the road
      const ct = Math.cos(BOARD.turn);
      const st = Math.sin(BOARD.turn);
      const nx = -side * rx * ct - fx * st; // the way the face looks
      const nz = -side * rz * ct - fz * st;
      const ux = nz;
      const uz = -nx; // left to right, as seen from in front
      const ground = track.groundAt(bd.s, bd.x);
      const y0 = ground + BOARD.lift;
      const y1 = y0 + BOARD.h;
      const hw = BOARD.w / 2;
      const cx = p.x + nx * 0.02;
      const cz = p.z + nz * 0.02;
      const lx = cx - ux * hw;
      const lz = cz - uz * hw;
      const qx = cx + ux * hw;
      const qz = cz + uz * hw;
      // Bottom left, bottom right, top right; bottom left, top right, top left.
      pos.push(lx, y0, lz, qx, y0, qz, qx, y1, qz, lx, y0, lz, qx, y1, qz, lx, y1, lz);
      for (let k = 0; k < 6; k++) nor.push(nx, 0, nz);
      uv.push(0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1);
      const yaw = Math.atan2(nx, nz); // BOX: x along the face, z the way it looks
      b.add(BOX, { x: p.x - nx * 0.12, y: (y0 + y1) / 2, z: p.z - nz * 0.12,
        sx: BOARD.w + 0.5, sy: BOARD.h + 0.5, sz: 0.2, yaw }, back);
      const top = y0 + BOARD.h / 2;
      for (const off of BOARD.legs) {
        b.add(BOX, { x: p.x + ux * off - nx * 0.4, y: (ground - 0.5 + top) / 2, z: p.z + uz * off - nz * 0.4,
          sx: 0.4, sy: top - ground + 0.5, sz: 0.4, yaw }, steel);
      }
    }
    return geometry({ pos, nor, uv });
  }

  /// Roadside objects picked per segment from its region (town buildings
  /// in rows), marker posts every 50 m, rocks on the road, scree, bridge
  /// timber, ramps and cliff warning signs, added to `b`; their shadows to
  /// `shadows`. Pauses after every segment (see buildSteps).
  *buildScenery(c, i0, i1, chunk, b, shadows) {
    const { track, world } = this;
    const segLen = track.segLen;
    const edge = track.edge;
    const put = this.scenePutter(chunk, b, shadows);
    // Nothing grows into a billboard (boards near this chunk's edges too).
    const boardsNear = [c - 1, c, c + 1].flatMap((k) => this.inChunk("boards", k));
    for (let i = i0; i < i1; i++) {
      // Nothing grows in a river.
      if (track.riverAt((i + 0.5) * segLen)) continue;
      if (i % 10 === 0) {
        for (const side of [-1, 1]) put("post", i * segLen, side * (world.halfWidth + 1.6), 1.1, -track.point(i).th, 0);
      }
      const { a, b: kb, u } = track.regionMix((i + 0.5) * segLen);
      const h = hash(i - this.lapStart(i));
      if (this.lapSegs && this.atLine(i)) {
        put("gate", i * segLen, 0, 1, -track.point(i).th, 0, false);
      }
      const region = REGION_SCENERY[(h % 1000) / 1000 < u ? kb : a];
      this.townRows(put, region, i, boardsNear);
      this.roadsideObjects(put, region, i, h, boardsNear);
      yield;
    }
    this.outcrops(i0, i1, put);
    for (const rock of this.inChunk("rocks", c)) {
      put("boulder", rock.s, rock.x, 1, ((rock.h >>> 8) % 628) / 100, rock.h, false);
    }
    for (const scree of this.inChunk("screes", c)) {
      for (let k = 0; k < 9; k++) {
        const h = hash(scree.h + k * 13);
        const s = scree.s - 4 + (h % 1000) / 1000 * 22;
        const out = edge + 1.5 + ((h >>> 10) % 1000) / 1000 * 7;
        put("rock", s, scree.side * out, 1.2 + ((h >>> 20) % 100) / 60, (h % 628) / 100, h);
      }
    }
    this.buildBridges(i0 * segLen, i1 * segLen, chunk, b);
    const p = {};
    for (const name of ["ramps", "signs"]) {
      for (const o of this.inChunk(name, c)) {
        this.local(chunk, o.s, o.x, p);
        put(name === "ramps" ? "ramp" : "sign", o.s, o.x, 1, -p.th, 0, false);
      }
    }
  }

  /// Rocks breaking out of the valley walls where they are steep (see
  /// OUTCROP_CHANCE), half sunk into the slope.
  outcrops(i0, i1, put) {
    const { track } = this;
    for (let i = i0; i < i1; i++) {
      const s = (i + 0.5) * track.segLen;
      for (const side of [-1, 1]) {
        const h = hash(i * 2 + (side > 0) + 7_000_003);
        if ((h % 1000) / 1000 >= OUTCROP_CHANCE) continue;
        const x = side * (OUTCROP_FROM + ((h >>> 10) % 1000) / 1000 * (OUTCROP_TO - OUTCROP_FROM));
        const steep = Math.abs(track.groundAt(s, x + 2) - track.groundAt(s, x - 2)) / 4;
        if (steep < OUTCROP_STEEP) continue;
        put("rock", s, x, 5 + ((h >>> 20) % 100) / 25, (h % 628) / 100, h);
      }
    }
  }

  /// put(kind, s, x, size, yaw, h, onGround = true): one scenery object
  /// (OBJECTS[kind]) at road position s, lateral x, on the ground (else at
  /// road height), with its shadow on the flat field.
  scenePutter(chunk, b, shadows) {
    const { track } = this;
    const edge = track.edge;
    const p = {};
    return (kind, s, x, size, yaw, h, onGround = true) => {
      this.local(chunk, s, x, p);
      const y = onGround ? track.groundAt(s, x) : track.roadHeight(s);
      const pal = track.paletteAt(s).lin;
      const [flex, top] = FLEX[kind] ?? [0, 1];
      b.bend(flex * size, y, top * size);
      const from = b.size;
      const r = OBJECTS[kind](b, p.x, y, p.z, size, yaw, pal, h, Math.abs(x) - edge);
      b.bend(0);
      shadeFoot(b, from, y);
      // Shadows lie flat, so only on the flat field (not up the valley walls).
      // A little away from the sun (M24 C).
      if (r > 0 && Math.abs(x) < FLAT + 4) {
        shadows.add(p.x + SHADOW_DIR[0] * r * 0.5, y + 0.06, p.z + SHADOW_DIR[1] * r * 0.5, r * 1.25, r * 1.25, yaw);
      }
    };
  }

  /// Grass tufts and flowers right beside the road, per region (nature.js
  /// REGION_TUFTS): [{ x, y, z, yaw, size, color, bloom }] (tuftMesh), null
  /// for none.
  buildTufts(i0, i1, chunk) {
    const { track } = this;
    const segLen = track.segLen;
    const list = [];
    const p = {};
    for (let i = i0; i < i1 && list.length < MAX_TUFTS; i++) {
      const mid = (i + 0.5) * segLen;
      if (track.riverAt(mid)) continue;
      const { a, b, u } = track.regionMix(mid);
      const h = hash((i - this.lapStart(i)) * 3 + 0x7a3f);
      const region = REGION_TUFTS[(h % 1000) / 1000 < u ? b : a];
      const pal = track.paletteAt(mid).lin;
      for (const side of [-1, 1]) {
        const n = tuftCount(region.per, ((h >>> (side > 0 ? 10 : 20)) % 1000) / 1000);
        for (let k = 0; k < n; k++) {
          const hk = hash(h + k * 131 + (side > 0 ? 7919 : 0));
          const s = i * segLen + ((hk % 1000) / 1000) * segLen;
          const x = side * (track.edge + TUFT_NEAR + (((hk >>> 10) % 1000) / 1000) * (TUFT_FAR - TUFT_NEAR));
          this.local(chunk, s, x, p);
          const shade = 0.85 + ((hk >>> 20) % 30) / 100;
          const color = mix(pal.grassB, pal.tuft, ((hk >>> 5) % 100) / 100).map((v) => v * shade);
          // Seed heads a little lighter than the blades, or a flower.
          let bloom = color.map((v) => Math.min(1, v * 1.25));
          if (region.blooms.length && ((hk >>> 15) % 100) / 100 < region.flowers) {
            bloom = region.blooms[(hk >>> 25) % region.blooms.length].map(toLinear);
          }
          list.push({ x: p.x, y: track.groundAt(s, x), z: p.z, yaw: ((hk >>> 3) % 628) / 100,
            size: 0.4 + ((hk >>> 12) % 30) / 100, color, bloom });
        }
      }
    }
    return list.length ? list : null;
  }

  /// Towns: buildings in rows along the street, square to it (one per lot
  /// on each side whose start falls in segment i).
  townRows(put, region, i, boardsNear) {
    const { track } = this;
    const segLen = track.segLen;
    const roadYaw = -track.point(i).th;
    const lap = this.lapStart(i); // lots are counted from the start of the lap
    (region.rows ?? []).forEach(([kind, lot, near, min, max, chance], row) => {
      for (let n = Math.ceil(((i - lap) * segLen) / lot); n * lot < (i - lap + 1) * segLen; n++) {
        for (const side of [-1, 1]) {
          const hr = hash(Math.imul(n, 7919) + row * 104729 + (side > 0 ? 1 : 0) * 15485863);
          if (hr % 1000 >= chance * 1000) continue;
          const s = lap * segLen + (n + 0.5) * lot;
          const offset = side * (track.edge + near);
          // Buildings reach up to 7 m either side of their middle across
          // the road; keep them out of the boards.
          const inBoard = boardsNear.some((bd) => Math.abs(s - bd.s) < lot / 2 + BOARD.w / 2 &&
            offset * bd.x > 0 && Math.abs(Math.abs(offset) - Math.abs(bd.x)) < 9.5);
          if (inBoard || track.riverAt(s)) continue;
          put(kind, s, offset, min + (max - min) * (((hr >>> 10) % 1000) / 1000), roadYaw, hash(hr));
        }
      }
    });
  }

  /// The region's roadside things for segment i (trees, cacti, tents, ...):
  /// `region.tries` chances, kinds weighted, from the hash `h`.
  roadsideObjects(put, region, i, h, boardsNear) {
    const segLen = this.track.segLen;
    const edge = this.track.edge;
    const clearOfBoards = (s, x) =>
      !boardsNear.some((bd) => Math.abs(s - bd.s) < BOARD.w && x * bd.x > 0 && Math.abs(Math.abs(x) - Math.abs(bd.x)) < 7);
    const total = region.kinds.reduce((sum, k) => sum + k[1], 0);
    for (let k = 0; k < region.tries; k++) {
      h = hash(h + k);
      if (h % 1000 >= region.chance * 1000) continue;
      const side = h & 1 ? 1 : -1;
      let r = (h >>> 8) % total;
      const [kind, , size, near, spread] = region.kinds.find((kd) => (r -= kd[1]) < 0);
      const h2 = hash(h ^ 0x5bd1e995);
      const offset = side * (edge + near + ((h >>> 4) % 1000) / 1000 * spread);
      const s = (i + (h2 % 1000) / 1000) * segLen;
      if (!clearOfBoards(s, offset)) continue;
      put(kind, s, offset, size * (0.75 + ((h >>> 16) % 50) / 100), ((h2 >>> 10) % 628) / 100, h2);
    }
  }
}

/// The chunks around the camera, in the scene: built by the chunk worker
/// when there is one (nearest first, MAX_ASKED at a time), else in the page
/// (see BUILD_NOW); kept up to MAX_CHUNKS.
export class Chunks {
  /// materials: { terrain, road, decal, water, scenery, shadow, billboard,
  /// tufts, life (life.js lifeMaterials) }; worker: a ChunkWorker (null: everything is built in the page).
  constructor(track, world, materials, parent, worker = null) {
    this.track = track;
    this.world = world;
    this.materials = materials;
    this.parent = parent;
    this.builder = new ChunkBuilder(track, world);
    this.span = this.builder.span;
    this.chunks = new Map(); // index -> chunk (insertion order = least recently used first)
    this.epoch = track.epoch;
    this.job = null; // the chunk being built in the page: { c, steps }
    this.filled = false; // everything in view was built once
    this.tuftShape = tuftGeometry();
    this.lifeShapes = lifeShapes();
    this.showLife = true; // the graphics level draws smoke (graphics.js)
    this.showTufts = true; // the graphics level draws them (graphics.js)
    this.simplerFrom = 300; // m: scenery in chunks farther off is drawn in its simpler shapes (graphics.js)
    this.standingFirst = true; // what stands on the ground is drawn before it (?ground=first: after)
    this.castShadows = false; // scenery and boards cast real sun shadows (High)
    this.worker = worker && !worker.broken ? worker : null;
    this.asked = new Set(); // chunks the worker is building for us
    this.arrived = []; // what it built, put in the scene at the next update
    this.worker?.start(this, world);
  }

  /// Is the chunk under road position `camU` missing (a jump far away:
  /// a respawn, someone else to watch)?
  missing(camU) {
    return this.track.epoch !== this.epoch || !this.chunks.has(Math.floor(camU / this.span));
  }

  /// Shows the chunks between `back` m behind and `ahead` m in front of
  /// road position `camU`, placed relative to `origin` (x, z), and has the
  /// missing ones built. `covered`: the picture isn't shown yet, so building
  /// in the page may take longer, and the chunks near the camera are built
  /// bit by bit too, nearest first (M25 D1), not all in one frame. Returns
  /// how far ahead everything is there (m; Infinity: all of it).
  update(camU, back, ahead, origin, covered = false) {
    const { track, span } = this;
    if (track.epoch !== this.epoch) {
      // The road was laid out afresh (a jump far away): rebuild.
      this.dispose();
      this.epoch = track.epoch;
    }
    for (const data of this.arrived) {
      this.asked.delete(data.c);
      if (!this.chunks.has(data.c)) this.assemble(data);
    }
    this.arrived.length = 0;
    for (const chunk of this.chunks.values()) chunk.group.visible = false;
    const pending = []; // missing chunks: { c, rank }
    let built = Infinity;
    for (let c = Math.floor((camU - back) / span); c <= Math.floor((camU + ahead) / span); c++) {
      const dist = Math.max(0, c * span - camU);
      let chunk = this.chunks.get(c);
      if (!chunk) {
        // In the page: build what is close right away; farther chunks bit by bit.
        if (this.worker || dist > BUILD_NOW || covered) {
          built = Math.min(built, dist);
          // Nearest first: the one under the camera, then by how far ahead
          // or behind.
          pending.push({ c, rank: c * span > camU ? dist : camU - (c + 1) * span });
          continue;
        }
        chunk = this.build(c);
      } else {
        this.chunks.delete(c);
        this.chunks.set(c, chunk);
      }
      this.show(chunk, origin);
      // Tufts only near the camera (they grow in before TUFT_GONE m).
      if (chunk.tufts) chunk.tufts.visible = this.showTufts && c * span < camU + TUFT_GONE;
      if (chunk.life.flags) chunk.life.flags.visible = dist < FLAGS_GONE;
      if (chunk.life.smoke) chunk.life.smoke.visible = this.showLife && dist < SMOKE_GONE;
      this.pickShapes(chunk, dist);
      for (const mesh of chunk.casters ?? []) mesh.castShadow = this.castShadows;
    }
    pending.sort((a, b) => a.rank - b.rank);
    if (!pending.length) this.filled = true;
    else if (this.worker) this.ask(pending);
    else this.workOn(pending, covered ? BUILD_COVERED_MS : !this.filled || built < BUILD_SOON ? BUILD_SOON_MS : BUILD_MS);
    this.evict();
    this.builder.forget(track.road.indexOf(camU));
    return built;
  }

  /// The scenery of a chunk starting `dist` m ahead: as it looks close up, or
  /// the simpler shapes for far off (scenery.js MeshBuilder; M39 B).
  pickShapes(chunk, dist) {
    const simpler = dist > this.simplerFrom + (chunk.simpler ? 0 : SIMPLER_KEEP);
    if (simpler === (chunk.simpler ?? false)) return;
    chunk.simpler = simpler;
    const geo = chunk.geos.scenery;
    if (geo) geo.setDrawRange(...(simpler ? geo.userData.far : geo.userData.near));
  }

  /// Asks the worker for the nearest missing chunks (`pending`, nearest
  /// first), MAX_ASKED at a time.
  ask(pending) {
    for (const { c } of pending) {
      if (this.asked.size >= MAX_ASKED) return;
      if (this.asked.has(c)) continue;
      this.asked.add(c);
      this.worker.ask(c, this.track);
    }
  }

  /// An answer from the worker: a chunk built (or why it couldn't be).
  /// Answers for an earlier world or road layout are dropped.
  arrive(msg) {
    if (!this.worker || msg.gen !== this.worker.gen) return;
    if (msg.error) this.worker.fail(msg.error);
    else if (msg.epoch === this.epoch) this.arrived.push(msg.chunk);
  }

  /// The worker can't build: from now on the page does.
  workerFailed() {
    this.worker = null;
    this.asked.clear();
  }

  /// Builds the missing chunks in the page (`pending`: { c, rank }, nearest
  /// first) for about `ms` milliseconds in all. The one begun earlier goes
  /// first while it is still wanted, so its work isn't lost.
  workOn(pending, ms) {
    const begun = pending.findIndex((p) => p.c === this.job?.c);
    if (begun > 0) pending.unshift(...pending.splice(begun, 1));
    const until = performance.now() + ms;
    for (const { c } of pending) {
      if (!this.work(c, until - performance.now()) || performance.now() >= until) return;
    }
  }

  show(chunk, origin) {
    const g = chunk.group;
    g.matrix.makeTranslation(chunk.ox - origin.x, 0, chunk.oz - origin.z);
    g.matrixWorldNeedsUpdate = true;
    g.visible = true;
  }

  evict() {
    for (const [c, chunk] of this.chunks) {
      if (this.chunks.size <= MAX_CHUNKS) break;
      if (chunk.group.visible) continue;
      this.remove(chunk);
      this.chunks.delete(c);
    }
  }

  remove(chunk) {
    this.parent.remove(chunk.group);
    for (const geo of Object.values(chunk.geos)) geo.dispose();
    if (chunk.tufts) {
      chunk.tufts.geometry.dispose();
      chunk.tufts.dispose();
    }
    dropLife(chunk.life);
  }

  dispose() {
    for (const chunk of this.chunks.values()) this.remove(chunk);
    this.chunks.clear();
    this.job = null;
    this.filled = false;
    this.asked.clear();
    this.arrived.length = 0;
  }

  /// Chunk c, built in the page at once (or finished, if it was being built).
  build(c) {
    this.work(c, Infinity);
    return this.chunks.get(c);
  }

  /// Builds on chunk c in the page for about `ms` milliseconds; returns
  /// whether it is done.
  work(c, ms) {
    if (this.job?.c !== c) this.job = { c, steps: this.builder.steps(c) };
    const until = performance.now() + ms;
    do {
      const step = this.job.steps.next();
      if (step.done) {
        this.job = null;
        this.assemble(step.value);
        return true;
      }
    } while (performance.now() < until);
    return false;
  }

  /// Puts a built chunk (ChunkBuilder.steps) in the scene.
  assemble(data) {
    const chunk = { ox: data.ox, oz: data.oz, geos: {} };
    const g = new THREE.Group();
    g.matrixAutoUpdate = false;
    for (const [name, arrays] of Object.entries(data.geos)) {
      const geo = toGeometry(arrays);
      freeOnceSent(geo);
      chunk.geos[name] = geo;
      const mesh = new THREE.Mesh(geo, this.materials[name]);
      mesh.matrixAutoUpdate = false;
      mesh.receiveShadow = SHADED.includes(name);
      if (this.standingFirst && STANDING.includes(name)) mesh.renderOrder = -1;
      if (CASTERS.includes(name)) (chunk.casters ??= []).push(mesh);
      g.add(mesh);
    }
    chunk.tufts = data.tufts && tuftMesh(this.tuftShape, this.materials.tufts, data.tufts);
    if (chunk.tufts) {
      chunk.tufts.receiveShadow = true;
      g.add(chunk.tufts);
    }
    chunk.life = lifeMeshes(this.lifeShapes, this.materials.life, data.notes ?? []);
    for (const mesh of Object.values(chunk.life)) g.add(mesh);
    chunk.group = g;
    this.parent.add(g);
    this.chunks.set(data.c, chunk);
    return chunk;
  }
}

/// The page's end of the chunk worker (chunkworker.js; M25 D2), used by one
/// world after another: the `Chunks` started last gets the answers. Each
/// request carries how the road is laid out (`Track.state`) and the road
/// data the worker doesn't have yet (it keeps the stretches held, one either
/// side).
export class ChunkWorker {
  /// port: a Worker running chunkworker.js, or a stand-in (tests) with
  /// postMessage, onmessage and onerror.
  constructor(port) {
    this.port = port;
    this.gen = 0; // counts worlds: answers name the one they were built for
    this.owner = null;
    this.sent = new Set(); // stretches of road data the worker has
    this.broken = false;
    port.onmessage = (e) => this.owner?.arrive(e.data);
    port.onerror = (e) => this.fail(e?.message || "the chunk worker didn't start");
  }

  /// Builds for `owner` (a Chunks) in `world` from now on.
  start(owner, world) {
    this.owner = owner;
    this.gen++;
    this.sent.clear();
    const { segLen, halfWidth, rumbleWidth, hazardNumbers, lap, road } = world;
    this.port.postMessage({
      type: "world", gen: this.gen,
      world: { segLen, halfWidth, rumbleWidth, hazardNumbers, lap, chunkLen: road.chunkLen, segs: road.segs },
    });
  }

  /// Asks for chunk c on the road as `track` has it laid out.
  ask(c, track) {
    const state = track.state();
    const want = [];
    for (let k = state.lo - 1; k <= state.hi + 1; k++) want.push(k);
    const roads = want.filter((k) => !this.sent.has(k)).map((k) => track.road.chunk(k));
    const drop = [...this.sent].filter((k) => !want.includes(k));
    this.sent = new Set(want);
    this.port.postMessage({ type: "build", gen: this.gen, c, track: state, roads, drop });
  }

  /// The worker can't build (it didn't start, or a chunk failed): the page
  /// builds from now on, for this world and the next.
  fail(why) {
    if (this.broken) return;
    this.broken = true;
    console.warn(`The world is built in the page: ${why}`);
    this.owner?.workerFailed();
  }
}

/// The chunk worker, or null where workers can't run modules.
export function startChunkWorker() {
  try {
    return new ChunkWorker(new Worker(new URL("./chunkworker.js", import.meta.url), { type: "module" }));
  } catch (err) {
    console.warn("No chunk worker:", err);
    return null;
  }
}

/// The array buffers of a built chunk (to hand over without copying).
export function chunkBuffers(data) {
  return Object.values(data.geos).flatMap(buffersOf);
}

/// A speed pad: a dark blue strip with bright arrows pointing ahead.
function padDecal(d, pad) {
  const mid = (pad.xMin + pad.xMax) / 2;
  const half = (pad.xMax - pad.xMin) / 2;
  d.quad(pad.s, pad.s + pad.len, pad.xMin, pad.xMax, PAD_BASE, DECAL_LIFT + 0.01);
  for (let k = 0; k < 3; k++) {
    const back = pad.s + 0.5 + k * 1.4;
    const tip = back + 1.0;
    const t = 0.45;
    for (const side of [-1, 1]) {
      const outer = mid + side * half * 0.8;
      d.poly([[back, outer], [back + t, outer], [tip + t, mid], [tip, mid]], PAD_ARROW, DECAL_LIFT + 0.02);
    }
  }
}

/// The ground's normal from its slope across the road and along it, where
/// the road heads `th`.
function slopeNormal(across, along, th) {
  const nx = -across * Math.cos(th) - along * Math.sin(th);
  const nz = -across * Math.sin(th) + along * Math.cos(th);
  const len = Math.hypot(nx, 1, nz);
  return [nx / len, 1 / len, nz / len];
}

/// Triangles for a terrain grid of `rows` × `w`, leaving out the middle
/// column gap where the road lies.
function terrainIndex(rows, w) {
  const index = [];
  for (let r = 0; r + 1 < rows; r++) {
    for (let j = 0; j + 1 < w; j++) {
      if (j === w / 2 - 1) continue; // the road lies here
      const a = r * w + j;
      const b = a + 1;
      const cc = a + w + 1;
      const d = a + w;
      index.push(a, b, cc, a, cc, d);
    }
  }
  return index;
}

/// How much light the ground gets at a vertex (height y, x m across) for
/// lying in a hollow or on a crest: its neighbours across (left yl at xl,
/// right yr at xr) and along (before and after); see HOLLOW.
export function hollowLight(yl, y, yr, xl, x, xr, before, after) {
  const acrossLine = xr === xl ? y : yl + ((yr - yl) * (x - xl)) / (xr - xl);
  const deep = acrossLine - y + ((before + after) / 2 - y);
  return deep > 0 ? 1 - Math.min(HOLLOW_MOST, deep * HOLLOW) : 1 + Math.min(RIDGE_MOST, -deep * RIDGE);
}

/// Darkens what the builder `b` got since `from` (numbers) toward its foot
/// at height `base`, and where it faces down (see FOOT_DARK); not what
/// shines by itself.
export function shadeFoot(b, from, base) {
  const { pos, nor, col, sway } = b;
  let top = base;
  for (let k = from; k < b.size; k += 3) top = Math.max(top, pos[k + 1]);
  const up = Math.min(FOOT_MOST, (top - base) * FOOT_UP);
  for (let k = from; k < b.size; k += 3) {
    if (sway[k / 3] < 0) continue;
    const t = up > 0 ? Math.min(1, Math.max(0, (pos[k + 1] - base) / up)) : 1;
    let light = FOOT_DARK + (1 - FOOT_DARK) * t * t * (3 - 2 * t);
    if (nor[k + 1] < -0.3) light *= UNDER_DARK;
    col[k] *= light;
    col[k + 1] *= light;
    col[k + 2] *= light;
  }
}

/// GeoData (geodata.js) from flat arrays: position and normal (3 numbers
/// per vertex), color (3), uv (2), the ground's pattern (surface, 3) and
/// where on the water (waterAt, 2) when given, and an index when given.
function geometry({ pos, nor, col, uv, surface, waterAt, index }) {
  return geoData({
    position: [pos, 3], normal: [nor, 3], color: col && [col, 3], uv: uv && [uv, 2], surface: surface && [surface, 3],
    waterAt: waterAt && [waterAt, 2],
  }, index);
}
