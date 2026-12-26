// How a horse's last real races went, from the game's public address (nobody's name is in it).

const SUMMARIES = "https://airace.fun/featured/summaries";

const counted = (counts) => Object.entries(counts).map(([what, n]) => `${n} ${what}`).join(", ") || "none";

/** A line a race for horse `number`, from the summaries the server keeps (newest first). */
export function raceLines(summaries, number) {
  return summaries.flatMap((s) => {
    const r = s.runners.find((r) => r.horse?.number === number);
    if (!r) return [];
    const first = s.runners[0]?.finish_s;
    const behind = r.finish_s && first ? `${(r.finish_s - first).toFixed(1)} s behind the winner` : "not finished";
    return [
      `${s.laps} x ${s.lap_km} km: place ${r.place} of ${s.runners.length} (from ${r.grid} on the grid), ${behind}; ` +
      `place at each km ${r.place_at_km.join(" ")}; knocked off ${r.knocked_off} riders; falls: ${counted(r.falls)}; ` +
      `stumbles: ${counted(r.stumbles)}; spells cast: ${counted(r.spells_cast)}; pads ${r.speed_pads}, slingshots ${r.slingshots}, ` +
      `good landings ${r.good_landings}` +
      (r.code_crashed ? `; YOUR CODE CRASHED at ${r.code_crashed.t} s: ${r.code_crashed.why}` : r.by_code ? "" : " (not by your code)"),
    ];
  });
}

/** Without them (the server is away, or older) the agent works all the same. */
export async function lastRaces(number, log, fetcher = fetch) {
  try {
    const response = await fetcher(SUMMARIES, { signal: AbortSignal.timeout(20_000) });
    if (!response.ok) throw new Error(String(response.status));
    return raceLines(await response.json(), number);
  } catch (e) {
    log(`no real races to show (${e.message})`);
    return [];
  }
}
