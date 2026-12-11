// Milestones (M16 C): every 10 km of your total. Pure, so it can be reasoned
// about without the page.

export const MILESTONE_M = 10_000;
/// A jump bigger than this between two looks is a restore (your saved km
/// arriving on joining), not riding, and passes no milestone.
const MAX_STEP_M = 1000;

/// The milestone in km passed going from `prev` to `now` metres of total
/// progress, or 0. `prev` null means not known yet (nothing passed).
export function milestonePassed(prev, now, step = MILESTONE_M) {
  if (prev === null || !(now > prev) || now - prev > MAX_STEP_M) return 0;
  const k = Math.floor(now / step);
  return k > 0 && k > Math.floor(prev / step) ? (k * step) / 1000 : 0;
}
