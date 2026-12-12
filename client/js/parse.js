// The WASM `Game` hands riders, orbs and road objects over as flat number
// arrays (cheap to pass); these turn them into objects. Pure, so Node can
// test them (tests/client/).

/// Rider objects from the flat array (see Game.riders, `stride` numbers
/// each), player first.
export function parseRiders(arr, stride) {
  const out = [];
  for (let o = 0; o < arr.length; o += stride) {
    out.push({
      id: arr[o],
      s: arr[o + 1],
      x: arr[o + 2],
      speed: arr[o + 3],
      gait: arr[o + 4],
      mounted: arr[o + 5] === 1,
      running: arr[o + 6] === 1,
      horseS: arr[o + 7],
      horseX: arr[o + 8],
      horseSpeed: arr[o + 9],
      kicking: arr[o + 10] === 1,
      kickTime: arr[o + 11],
      kickSide: arr[o + 12],
      height: arr[o + 13],
      streak: arr[o + 14],
      effects: arr[o + 15],
    });
  }
  return out;
}

/// Orbs that are there, from Game.orbs() ([s, x, available] triples).
export function parseOrbs(arr) {
  const out = [];
  for (let o = 0; o < arr.length; o += 3) {
    if (arr[o + 2]) out.push({ s: arr[o], x: arr[o + 1] });
  }
  return out;
}

/// Spell objects and hazards on the road, from Game.entities() ([kind (0
/// vine, 1 tree, 2 boulder, 3 rocket, 4 stampede), s, x, ttl, owner, phase
/// (0 falling, 1 down, 2 gone; a stampede: 0 running, 1 leaving, 2 gone),
/// id]).
export function parseEntities(arr) {
  const out = [];
  for (let o = 0; o < arr.length; o += 7) {
    out.push({ kind: arr[o], s: arr[o + 1], x: arr[o + 2], ttl: arr[o + 3], owner: arr[o + 4], phase: arr[o + 5],
      id: arr[o + 6] });
  }
  return out;
}

/// The race from Game.race_state() (8 numbers, then 8 per rider in race
/// order): { laps, lapLength, line, countdown, time, over, endsIn (s, or
/// null), me (rider id, or -1), lines: [{ id, bot, s, laps, finish (s, or
/// null), bestLap (s, or null), unseats, out (left before the finish) }] }; null
/// when there is no race.
export function parseRace(arr) {
  if (arr.length < 8) return null;
  const orNull = (v) => (v < 0 ? null : v);
  const lines = [];
  for (let o = 8; o < arr.length; o += 8) {
    lines.push({
      id: arr[o],
      bot: arr[o + 1] === 1,
      s: arr[o + 2],
      laps: arr[o + 3],
      finish: orNull(arr[o + 4]),
      bestLap: orNull(arr[o + 5]),
      unseats: arr[o + 6],
      out: arr[o + 7] === 1,
    });
  }
  return {
    laps: arr[0],
    lapLength: arr[1],
    line: arr[2],
    countdown: arr[3],
    time: arr[4],
    over: arr[5] === 1,
    endsIn: orNull(arr[6]),
    me: arr[7],
    lines,
  };
}

/// The race's standings panel for rider `id`: the leader, then up to `each`
/// riders either way of `id` by place (more on one side when the other runs
/// out), each line with its `place`.
export function raceRows(lines, id, each) {
  const placed = lines.map((l, k) => ({ ...l, place: k + 1 }));
  const at = Math.max(0, lines.findIndex((l) => l.id === id));
  const size = 2 * each + 1;
  const from = Math.max(0, Math.min(at - each, lines.length - size));
  const rows = placed.slice(from, from + size);
  return from > 0 ? [placed[0], ...rows] : rows;
}

/// Standings rows from Game.standings() (`stride` numbers each; a row
/// starting with a negative id is empty): row k, or null.
export function standingLine(a, k, stride) {
  const o = k * stride;
  if (!(o < a.length) || a[o] < 0) return null;
  return { id: a[o], km: a[o + 1], ds: a[o + 2], mounted: a[o + 4] === 1, secs: a[o + 5] };
}

/// The riders around you to list on a phone: `total` of them, half ahead and
/// half behind; where one side has fewer, the other fills up (nobody ahead:
/// all behind). Both lists are closest first.
export function phoneRows(ahead, behind, total = 4) {
  const back = Math.min(behind.length, total - Math.min(total / 2, ahead.length));
  return { ahead: ahead.slice(0, total - back), behind: behind.slice(0, back) };
}
