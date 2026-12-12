// The static world near you on the endless road (M16 D), fetched from the
// WASM `Game` one stretch (chunk, 3 km) at a time and cached: segment
// curvature and heights, rocks / mud / pads / ramps, cliffs, hazard sites,
// herds of cattle, broken bridges, rain, billboards and themed regions. Everything here is
// fixed for the world seed, so a stretch is fetched once while it is near.
// Positions are road positions: metres from the start line (plain JS
// numbers are exact enough for that).

const KEEP = 3; // chunks kept either side of the one in use

export class RoadData {
  constructor(game) {
    this.game = game;
    this.chunkLen = game.chunk_length;
    this.segLen = game.segment_length;
    this.segs = Math.round(this.chunkLen / this.segLen);
    this.chunks = new Map(); // index -> stretch
  }

  /// Which chunk holds road position s.
  indexOf(s) {
    return Math.floor(s / this.chunkLen);
  }

  /// Stretch k (fetched now if needed): { k, start, end, curves, heights
  /// (one more than curves: the next stretch's first), obstacles [{ kind 0
  /// rock / 1 mud / 2 pad / 3 ramp, s, len, xMin, xMax }], cliffs [{ s, drop }],
  /// sites [{ id, kind 0 tree / 1 rockfall, s, side }], stampedes [{ id, s,
  /// x (the middle of the road the herd covers once it runs) }], bridges [{ s, len,
  /// beamMin, beamMax }], rain [{ s, len }], billboards [{ slot, s, x }],
  /// regions [{ index, start, length, kind }] (those overlapping it, 200 m
  /// either side included) }.
  chunk(k) {
    let c = this.chunks.get(k);
    if (c) return c;
    const g = this.game;
    const start = k * this.chunkLen;
    const end = start + this.chunkLen;
    const mine = (s) => s >= start && s < end;
    const groups = (arr, n, make) => {
      const out = [];
      for (let o = 0; o < arr.length; o += n) out.push(make(arr, o));
      return out;
    };
    c = {
      k,
      start,
      end,
      curves: g.segment_curves(k * this.segs, this.segs),
      heights: g.segment_heights(k * this.segs, this.segs + 1),
      obstacles: groups(g.obstacles(start, end), 5, (a, o) => ({
        kind: a[o], s: a[o + 1], len: a[o + 2], xMin: a[o + 3], xMax: a[o + 4],
      })).filter((x) => mine(x.s)),
      cliffs: groups(g.cliffs(start, end), 2, (a, o) => ({ s: a[o], drop: a[o + 1] })).filter((x) => mine(x.s)),
      sites: groups(g.hazard_sites(start, end), 4, (a, o) => ({
        id: a[o], kind: a[o + 1], s: a[o + 2], side: a[o + 3],
      })).filter((x) => mine(x.s)),
      stampedes: groups(g.stampedes(start, end), 3, (a, o) => ({ id: a[o], s: a[o + 1], x: a[o + 2] }))
        .filter((x) => mine(x.s)),
      bridges: groups(g.bridges(start, end), 4, (a, o) => ({
        s: a[o], len: a[o + 1], beamMin: a[o + 2], beamMax: a[o + 3],
      })).filter((x) => mine(x.s)),
      rain: groups(g.rain(start, end), 2, (a, o) => ({ s: a[o], len: a[o + 1] })).filter((x) => mine(x.s)),
      billboards: groups(g.billboards(start, end), 3, (a, o) => ({ slot: a[o], s: a[o + 1], x: a[o + 2] }))
        .filter((x) => mine(x.s)),
      regions: groups(g.regions(start - 200, end + 200), 4, (a, o) => ({
        index: a[o], start: a[o + 1], length: a[o + 2], kind: a[o + 3],
      })),
    };
    this.chunks.set(k, c);
    return c;
  }

  /// Things of one kind (`name`: obstacles, cliffs, sites, stampedes,
  /// bridges, rain, billboards) from road position `from` to `to`, from the stretches
  /// they lie in.
  between(name, from, to) {
    const out = [];
    for (let k = this.indexOf(from - 50); k <= this.indexOf(to); k++) {
      for (const x of this.chunk(k)[name]) {
        const end = x.s + (x.len ?? 0);
        if (end >= from && x.s <= to) out.push(x);
      }
    }
    return out;
  }

  /// The region holding s: { index, start, length, kind }.
  regionAt(s) {
    for (const r of this.chunk(this.indexOf(s)).regions) {
      if (s >= r.start && s < r.start + r.length) return r;
    }
    return this.chunk(this.indexOf(s)).regions[0];
  }

  /// Drops stretches far from road position s (fetched again if needed).
  keepNear(s) {
    const here = this.indexOf(s);
    for (const k of this.chunks.keys()) {
      if (Math.abs(k - here) > KEEP) this.chunks.delete(k);
    }
  }
}
