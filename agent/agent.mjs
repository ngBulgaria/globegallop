// The agent of a horse (M31 C): shows a model the horse's code, notes, last riding test and last races, asks for the next
// version, puts it through the riding test, and tells it what was wrong, three tries in all.
//
//   node agent/agent.mjs 1            horse 1, with the model HORSE_MODELS gives it
//   node agent/agent.mjs --list       the horses that have a model, as JSON (--list 7: only that one, if it has)
//
// OPENROUTER_API_KEY and HORSE_MODELS ("1=maker/model:free 2=...") come from the environment or .env. A version that passed is put in
// target/agent/passed/NN/: horses/NN-name/ as it would be (ride.rs, decisions.md), and about.json. Nothing in horses/ is touched.
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ask } from "./ask.mjs";
import { Container } from "./container.mjs";
import { entry, recent, withEntry } from "./decisions.mjs";
import { firstMessage, namesItself, parseAnswer, problemWith, racedText, shortly } from "./prompt.mjs";
import { lastRaces } from "./races.mjs";

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");
const TRIES = 3;

if (existsSync(join(REPO, ".env"))) process.loadEnvFile(join(REPO, ".env"));

/** "1=maker/model 12=other/model" -> Map(1 -> "maker/model", ...) */
function models() {
  const pairs = (process.env.HORSE_MODELS ?? "").split(/[\s,]+/).filter(Boolean).map((p) => p.split("="));
  return new Map(pairs.map(([horse, model]) => [Number(horse), model]));
}

const read = (...path) => {
  const file = join(REPO, ...path);
  return existsSync(file) ? readFileSync(file, "utf8") : "";
};

async function improve(number, model, key) {
  const start = Date.now();
  const log = (line) => console.log(`[${number}] ${line} (${Math.round((Date.now() - start) / 1000)} s)`);
  const folder = readdirSync(join(REPO, "horses")).find((f) => Number(f.slice(0, 2)) === number);
  if (!folder) throw new Error(`no horse ${number}`);
  const passed = join(REPO, "target/agent/passed", folder.slice(0, 2));
  rmSync(passed, { recursive: true, force: true });

  const code = read("horses", folder, "ride.rs");
  const horse = JSON.parse(read("horses", folder, "horse.json"));
  const decisions = read("horses", folder, "decisions.md");
  const container = new Container(REPO, join(REPO, "target/agent", `work-${folder.slice(0, 2)}`));
  // One seed for all of it: versions are compared on the same roads, new ones each week.
  const seed = Math.floor(Math.random() * 2 ** 32);
  const now = await container.test(folder, null, seed);
  if (!now.report) throw new Error(`the horse as it is doesn't build: ${now.build}`);
  log(`as it is now: ${racedText(now.report.raced)}`);

  const messages = [{
    role: "user",
    content: firstMessage({
      brief: read("agent/brief.txt"),
      api: read("horse-code/api/src/lib.rs") + "\n// === rules.rs ===\n" + read("horse-code/api/src/rules.rs"),
      horse,
      code,
      decisions: recent(decisions),
      example: read("horse-code/example/ride.rs"),
      report: now.report,
      races: await lastRaces(number, log),
    }),
  }];
  const failed = [];
  for (let attempt = 1; attempt <= TRIES; attempt++) {
    const text = await ask(model, messages, { key, log });
    // Kept to look into, on this machine only.
    mkdirSync(join(REPO, "target/agent/said"), { recursive: true });
    writeFileSync(join(REPO, "target/agent/said", `${folder.slice(0, 2)}-${attempt}.txt`), text);
    const answer = parseAnswer(text);
    let problem = answer.problem ?? null;
    let why = problem;
    if (!problem && namesItself(answer.changes + answer.notes + answer.code, model)) {
      problem = "Your answer names an AI model or its maker. Leave such names out everywhere.";
      why = "it named an AI model or its maker";
    }
    let result = null;
    if (!problem) {
      result = await container.test(folder, answer.code, seed);
      problem = problemWith(result, now.report, !code);
      why = shortly(result, now.report, !code);
    }
    if (!problem) {
      log(`try ${attempt} passed: ${racedText(result.report.raced)}`);
      const files = join(passed, "horses", folder);
      mkdirSync(files, { recursive: true });
      writeFileSync(join(files, "ride.rs"), answer.code);
      const about = {
        number, folder, horse, first: !code, date: new Date().toISOString().slice(0, 10),
        changes: answer.changes, notes: answer.notes, failed, before: now.report, after: result.report,
      };
      writeFileSync(join(files, "decisions.md"), withEntry(decisions, horse, entry(about)));
      writeFileSync(join(passed, "about.json"), JSON.stringify(about));
      return true;
    }
    failed.push(why);
    log(`try ${attempt} not good enough: ${why}`);
    messages.push({ role: "assistant", content: text }, { role: "user", content: problem });
  }
  return false;
}

const list = models();
if (process.argv[2] === "--list") {
  const only = process.argv[3] ?? "all";
  if (only !== "all" && !list.has(Number(only))) {
    console.error(`horse ${only} has no model in HORSE_MODELS`);
    process.exit(2);
  }
  console.log(JSON.stringify(only === "all" ? [...list.keys()] : [Number(only)]));
} else {
  const number = Number(process.argv[2]);
  const model = process.env.MODEL ?? list.get(number);
  const key = process.env.OPENROUTER_API_KEY;
  if (!number || !model || !key) {
    console.error("usage: node agent/agent.mjs <horse>, with OPENROUTER_API_KEY and HORSE_MODELS (\"1=maker/model\") in .env");
    process.exit(2);
  }
  try {
    process.exit((await improve(number, model, key)) ? 0 : 1);
  } catch (e) {
    console.error(`[${number}] ${e.message}`);
    process.exit(3);
  }
}
