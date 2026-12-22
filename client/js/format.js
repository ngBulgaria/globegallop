// Numbers as the HUD and the standings show them. Pure, so Node can test it
// (tests/client/).

/// Total km for show: one decimal, rounded down (so it never shows a
/// milestone early), with thousands separators: "1,234.5".
export function formatKm(m) {
  const km = Math.floor(Math.max(0, m) / 100) / 10;
  return km.toLocaleString("en", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}

/// "120 m" under a kilometre, else "1.84 km".
export function roadDistance(m) {
  const a = Math.abs(m);
  return a < 1000 ? `${Math.round(a)} m` : `${(a / 1000).toFixed(2)} km`;
}

/// "5 s", or "1:24" from a minute.
export function timeAway(s) {
  const t = Math.round(s);
  return t < 60 ? `${t} s` : `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
}

/// A time in a race as a clock shows it: "0:05", "7:05".
export function clockTime(s) {
  const t = Math.round(s);
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
}

/// "1st", "2nd", "3rd", "4th", ... "11th".
export function ordinal(n) {
  const teen = n % 100 >= 11 && n % 100 <= 13;
  return `${n}${(!teen && ["", "st", "nd", "rd"][n % 10]) || "th"}`;
}

/// A race time: "6:43.21", rounded down to `decimals`; under a minute "43.21".
export function raceTime(seconds, decimals = 2) {
  const unit = 10 ** decimals;
  const ticks = Math.floor(Math.max(0, seconds) * unit + 1e-6);
  const minutes = Math.floor(ticks / unit / 60);
  const rest = ((ticks - minutes * 60 * unit) / unit).toFixed(decimals);
  return minutes > 0 ? `${minutes}:${rest.padStart(decimals + 3, "0")}` : rest;
}

/// "Lap 2/3" for someone with `done` laps behind them.
export function lapText(done, laps) {
  return `Lap ${Math.min(done + 1, laps)}/${laps}`;
}

/// How a rider (`line` of parseRace) stands to the first, `first`: "+120 m"
/// behind, their time once finished, "out"; nothing for the first.
export function raceGap(line, first) {
  if (line.finish !== null) return `🏁 ${raceTime(line.finish)}`;
  if (line.out) return "out";
  return line.id === first.id ? "" : `+${roadDistance(first.s - line.s)}`;
}

const RACE_M_PER_S = 25; // about what riders average, falls included

/// "3 laps × 3 km = 9 km, about 7 min".
export function raceLength(laps, lapKm) {
  const minutes = Math.max(1, Math.round((laps * lapKm * 1000) / RACE_M_PER_S / 60));
  return `${laps} ${laps === 1 ? "lap" : "laps"} × ${lapKm} km = ${laps * lapKm} km, about ${minutes} min`;
}

/// "Waiting for Ada, Bo and 2 more".
export function waitingFor(names) {
  const shown = names.slice(0, names.length > 4 ? 3 : 4).join(", ");
  return `Waiting for ${shown}${names.length > 4 ? ` and ${names.length - 3} more` : ""}`;
}

/// A name cut to `max` characters, the last one "…" when it was longer.
export function shortName(name, max) {
  const letters = [...name]; // whole characters, not UTF-16 halves
  return letters.length <= max ? name : `${letters.slice(0, max - 1).join("").trimEnd()}…`;
}

const count = (n, one, many) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

/// A leaderboard row's numbers as text: `main`, the one the board is sorted
/// by ("km", "unseats" or "falls"), and `rest`, the other two.
export function boardNumbers({ progress_m, unseats, falls }, by) {
  const km = `${formatKm(progress_m)} km`;
  const others = { km, unseats: count(unseats, "knock-off", "knock-offs"), falls: count(falls, "fall", "falls") };
  const main = { km, unseats: unseats.toLocaleString("en"), falls: falls.toLocaleString("en") }[by];
  delete others[by];
  return { main, rest: Object.values(others).join(" · ") };
}
