// Which moments of a recorded race its highlights show, and how they are cut
// together (M36 B). A moment is as the server noted it (server/src/summary.rs):
// { t (s after GO), kind: "start", "lead", "knock_off" or "finish", riders }.
// Pure, so Node can test it (tests/client/).

const LENGTH_S = 60; // about how long the highlights are
/// How long before and after a moment is shown (s).
const AROUND = { start: [3, 6], lead: [3, 4], knock_off: [4, 3], finish: [6, 4] };
const around = ({ kind }) => AROUND[kind];
const shownFor = (m) => around(m)[0] + around(m)[1];

/// The start, the finish, and as many knock-offs and changes of the lead as
/// fit between them, in turn, the latest first: the end decides a race.
export function bestMoments(highlights) {
  const known = highlights.filter((m) => m.kind in AROUND);
  const best = known.filter((m) => m.kind === "start" || m.kind === "finish");
  const lists = ["knock_off", "lead"].map((kind) => known.filter((m) => m.kind === kind));
  let left = LENGTH_S - best.reduce((sum, m) => sum + shownFor(m), 0);
  while (lists.some((list) => list.length > 0)) {
    for (const list of lists) {
      const m = list.pop();
      if (m && (left -= shownFor(m)) >= 0) best.push(m);
    }
  }
  return best.sort((a, b) => a.t - b.t);
}

/// The stretches of the race to show, { from, to, moment (its first one) }:
/// moments close together are one.
export function clipsOf(moments) {
  const clips = [];
  moments.forEach((m, k) => {
    const [before, after] = around(m);
    const last = clips.at(-1);
    if (last && m.t - before < last.to + 1) last.to = Math.max(last.to, m.t + after);
    else clips.push({ from: m.t - before, to: m.t + after, moment: k });
  });
  return clips;
}

/// The moment on at `time` (its number; the latest, if several are), or -1.
export function momentAt(moments, time) {
  return moments.findLastIndex((m) => time >= m.t - around(m)[0] && time <= m.t + around(m)[1]);
}

export const startOf = (m) => m.t - around(m)[0];

/// What happens, in words.
export function momentText({ kind, riders }, nameOf) {
  const [a, b] = riders.map(nameOf);
  if (kind === "lead") return `${a} takes the lead`;
  if (kind === "knock_off") return `${a} knocks ${b} off`;
  return kind === "start" ? "The start" : "The finish";
}

/// Did the race end here as it did on the server? `race`: its riders' `ids`
/// and result `lines` in place order; `result`: Game.replay_result().
export function sameEnd({ ids, lines }, result) {
  return ids.length > 0 && result.length === 2 * ids.length &&
    ids.every((id, k) => result[2 * k] === id && Math.abs(result[2 * k + 1] - (lines[k]?.finish ?? -1)) < 0.01);
}
