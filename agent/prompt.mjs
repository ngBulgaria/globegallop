// What a model is told and what it answers, as text (pure: no files, no network).

/** How each prebuilt strategy rides, for a horse's first version. */
const STRATEGIES = {
  front_runner: "out in front from the start, looks only a little way ahead for a slipstream and pulls out to pass early",
  closer: "sits in the slipstream and passes nobody until late in the race, then at the first chance",
  shadow: "rides in somebody's slipstream whenever it can, and waits for a full tow before it slings past",
  brawler: "kicks riders beside it and jumps onto those ahead",
  caster: "steers for orbs from far off and casts its spells at once",
  risk_taker: "takes bends faster than is safe and goes for every pad and ramp",
};

const section = (title, text) => `=== ${title} ===\n${String(text).trim()}\n`;

/**
 * The first message about a horse.
 * brief: agent/brief.txt; api: the crate's sources; horse: its horse.json; code and decisions: "" if none yet;
 * example: another horse's code, for a horse without its own; report: the riding test's JSON of its current version;
 * races: how its last races went, a line each.
 */
export function firstMessage({ brief, api, horse, code, decisions, example, report, races }) {
  const drills = report.checks.map((c) => `- ${c.name} (${c.needed} of ${c.of} must go well): ${c.about}`);
  const strategy = STRATEGIES[horse.strategy];
  return [
    brief.trim(),
    "",
    section("THE CRATE gallop_horse_api, WHOLE", api),
    section("THE RIDING TEST'S CHECKS", drills.join("\n")),
    section("YOUR HORSE", `Number ${horse.number}, ${horse.name}. Until it had code of its own it rode as a "${horse.strategy.replaceAll("_", " ")}"` +
      `${strategy ? `: ${strategy}` : ""}.`),
    code
      ? section("YOUR CODE AS IT RACES NOW", code)
      : section("YOUR CODE", "None yet: this is your first version. Below is the code of another horse, which passes the test. " +
        "Learn from it how things are done, and take over what is any good, but ride your own race.\n\n" + example),
    section("YOUR DECISIONS SO FAR (decisions.md, newest first)", decisions || "None yet."),
    section(`THE RIDING TEST OF ${code ? "THAT CODE" : "YOUR HORSE AS IT RIDES NOW"}`, reportText(report)),
    section("YOUR LAST REAL RACES", races.length ? races.join("\n") : "Nothing to show yet."),
    code
      ? "Write the next version. It must pass the test and be at least as fast in the test's races as the code above."
      : "Write your first version.",
  ].join("\n");
}

/** A riding test's JSON in lines: every check, and for the failed ones what happened. */
export function reportText(report) {
  const lines = [];
  for (const c of report.checks) {
    lines.push(`${c.passed ? "ok  " : "FAIL"} ${c.name}: ${c.good} of ${c.of}${c.passed ? "" : ` (${c.needed} needed: ${c.about})`}`);
    if (c.passed) continue;
    for (const f of c.failures) {
      const at = f.at ? `, ${f.at[0].toFixed(0)} m, ${f.at[1].toFixed(1)} s` : "";
      lines.push(`     road ${f.track}${at}: ${f.what}`);
    }
  }
  if (report.raced) lines.push(racedText(report.raced));
  return lines.join("\n");
}

export function racedText(r) {
  return `Its ${r.races} races: ${r.pace.toFixed(2)} s a km (the slowest other horse ${r.slowest.toFixed(2)}), ` +
    `place ${r.place.toFixed(1)} on average, won ${r.won}, ${r.first_three} times in the first three.`;
}

/** The three parts of a model's answer, or what is wrong with it: { changes, notes, code } or { problem }. */
export function parseAnswer(text) {
  const part = (name) => {
    const from = text.lastIndexOf(`<${name}>`);
    if (from < 0) return null;
    const to = text.indexOf(`</${name}>`, from);
    return text.slice(from + name.length + 2, to < 0 ? undefined : to).trim();
  };
  let code = part("code");
  if (code === null) return { problem: "There was no <code> part in your answer." };
  if (!text.includes("</code>")) return { problem: "Your answer was cut off before </code>. Write less." };
  // Some put a fence around it all the same.
  code = code.replace(/^```[a-z]*\n/, "").replace(/\n```$/, "").trim();
  if (!/pub fn ride\b/.test(code)) return { problem: "There was no `pub fn ride` in the <code> part." };
  if (Buffer.byteLength(code) > 64 * 1024) return { problem: "The code is over 64 KB." };
  const lines = (s, most) => (s ?? "").split("\n").slice(0, most).join("\n").trim();
  return { changes: lines(part("changes"), 20), notes: lines(part("notes"), 80), code: code + "\n" };
}

/**
 * Is this version good enough? null, or what to tell the model. `result` is { report } or { build } (what the compiler said),
 * `now` the report of the version it would replace, on the same roads; `first`: that one isn't code yet.
 */
export function problemWith(result, now, first) {
  const again = "\n\nMake it right and answer again with all three parts, the code whole.";
  if (result.build !== undefined) {
    return `Your code didn't build:\n\n${result.build.slice(0, 6000)}${again}`;
  }
  const { report } = result;
  if (!report.passed) return `Your code didn't pass the riding test:\n\n${reportText(report)}${again}`;
  if (!first && report.raced.pace > now.raced.pace) {
    return `Your code passes the test, but is slower than your current one on the same roads: ${report.raced.pace.toFixed(2)} s a km, ` +
      `the current one ${now.raced.pace.toFixed(2)}.\n\n${reportText(report)}${again}`;
  }
  return null;
}

/** The same in a line, for the log and the horse's decisions.md. */
export function shortly(result, now, first) {
  if (result.build !== undefined) {
    return `it didn't build: ${(/^error(?!: failed to run).*/m.exec(result.build)?.[0] ?? "").slice(0, 200)}`;
  }
  const { checks, raced, passed } = result.report;
  if (!passed) return `failed ${checks.filter((c) => !c.passed).map((c) => `${c.name} (${c.good} of ${c.of})`).join(", ")}`;
  if (!first && raced.pace > now.raced.pace) return `slower: ${raced.pace.toFixed(2)} s a km, was ${now.raced.pace.toFixed(2)}`;
  return null;
}

/** Parts of models' names that are also plain words. */
const PLAIN = ["free", "latest", "recursive", "prime", "particle", "ultra", "super", "flash", "preview", "mini", "pro"];

/** The words of a model's id that must not show up in public ("maker/model-5:free" -> maker, model). */
export function secretWords(model) {
  return model.toLowerCase().split(/[^a-z]+/).filter((w) => w.length > 2 && !PLAIN.includes(w));
}

/** Whether a text names the model that wrote it. */
export function namesItself(text, model) {
  const words = new Set(text.toLowerCase().split(/[^a-z]+/));
  return secretWords(model).some((w) => words.has(w));
}
