// Who takes part in a race, for the front page (M32 B): the schedule's
// records (GET /featured) put together with the race's odds (GET /bets/odds).
// Pure, so Node can test it (tests/client/).

/// The strategies' names (shared/src/horses.rs).
export const STRATEGIES = {
  front_runner: "Front runner",
  closer: "Closer",
  shadow: "Shadow",
  brawler: "Brawler",
  caster: "Spell caster",
  risk_taker: "Risk taker",
};

/// How a horse of the stable rides, in a word or two: its strategy, or "AI-written" once an AI model writes its code (M31).
export const rides = (horse) => (horse?.coded ? "AI-written" : STRATEGIES[horse?.strategy] ?? horse?.strategy ?? "");

/// A runner's name with its mark, as in every list: 🏇 a person, 🤖 a horse whose code an AI model writes.
export const marked = (name, { person, coded } = {}) => (person ? "🏇 " : coded ? "🤖 " : "") + name;

/// One line for each runner of `race` (of `schedule`), the favourite first:
/// { key (as bets know them, null without odds), name, horse (its number) or
/// person (true), coded (an AI writes its code), strategy, wins, top3, races, form, win (the coefficient) }.
/// Without `odds` (not there yet) people come first, then the horses.
export function lineup(race, odds, schedule) {
  const stable = schedule.stable ?? [];
  const runners = odds?.race === race.id
    ? odds.runners
    : [
        ...race.people.map((name) => ({ name, person: true })),
        ...race.horses.map((name) => ({ name, horse: stable.find((h) => h.name === name)?.number })),
      ];
  const lines = runners.map((r) => {
    const record = r.person
      ? r.name && schedule.riders?.find((p) => p.name === r.name)
      : stable.find((h) => h.number === r.horse);
    return {
      key: r.key ?? null,
      name: r.name ?? "A rider",
      shown: Boolean(r.name), // a person without a name has no page
      horse: r.horse ?? null,
      person: Boolean(r.person),
      coded: Boolean(record?.coded),
      strategy: rides(record),
      wins: record?.wins ?? 0,
      top3: record?.top3 ?? 0,
      races: record?.races ?? 0,
      form: record?.form ?? [],
      win: r.win ?? null,
    };
  });
  // Sorting keeps the order of equals.
  return lines.sort((a, b) => (a.win ?? Infinity) - (b.win ?? Infinity) || 0);
}

/// The rider `step` places behind (1) or ahead of (-1) rider `id` among those
/// still riding in `riders` (the race order, from the frame), round the ends;
/// null: nobody else.
export function besideRider(riders, id, step) {
  const riding = riders.filter((r) => r.riding);
  const at = riding.findIndex((r) => r.id === id);
  if (riding.length === 0 || (riding.length === 1 && at === 0)) return null;
  if (at < 0) return riding[0].id;
  return riding[(at + step + riding.length) % riding.length].id;
}

/// What the line-up of a race stands at, in words.
export function lineupNote(race, open) {
  if (open) return "The field is set.";
  const left = race.seats - race.people.length;
  const seats = left === 0 ? "All seats are taken" : `${left} of ${race.seats} seats are still free`;
  return `The line-up may still change until 10 minutes before the start: ${seats}, and a person taking one replaces a horse.`;
}
