// Puts the versions that passed (target/agent/passed/, from agent.mjs) into one pull request: a commit a horse on a branch from
// develop, so one can be left out. Only a person merges it. Runs apart from the models' code, as it may write to the repository.
//
//   node agent/pull-request.mjs            on GitHub, with GH_TOKEN
//   node agent/pull-request.mjs --show     only prints what it would say
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { racedText, reportText } from "./prompt.mjs";

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");
const PASSED = join(REPO, "target/agent/passed");
const BRANCH = "horses/weekly";
/** All a version may bring. */
const FILES = ["ride.rs", "decisions.md"];

/** A model's words as they are: in a block nothing in them links, mentions anybody or ends the block. */
const quoted = (text) => "````text\n" + text.trim().replaceAll("````", "'''") + "\n````";

/** The pull request's text. `versions`: the about.json of each. */
export function body(versions) {
  const parts = versions.map((v) => [
    `## ${v.number} ${v.horse.name}${v.first ? " (its first code)" : ""}`,
    "",
    quoted(v.changes || "(It didn't say what changed.)"),
    "",
    `- Before: ${racedText(v.before.raced)}`,
    `- After: ${racedText(v.after.raced)}`,
    "",
    "<details><summary>Riding test</summary>",
    "",
    quoted(reportText(v.after)),
    "",
    "</details>",
  ].join("\n"));
  return [
    "New versions of the horses' code, written by their models. Each passed the riding test on roads new this week, on which the version " +
      "before was measured too. The words in the blocks are the models' own.",
    "",
    "**Read the code before merging:** it runs in the game's server. A commit a horse: to leave one out, take its commit back.",
    "",
    parts.join("\n\n"),
  ].join("\n").slice(0, 60_000);
}

function versions() {
  if (!existsSync(PASSED)) return [];
  const folders = readdirSync(PASSED).filter((d) => /^\d\d$/.test(d)).sort();
  return folders.map((d) => {
    const about = JSON.parse(readFileSync(join(PASSED, d, "about.json"), "utf8"));
    if (!/^\d\d-[a-z-]+$/.test(about.folder) || !existsSync(join(REPO, "horses", about.folder, "horse.json"))) {
      throw new Error(`not a horse's folder: ${about.folder}`);
    }
    return { ...about, files: FILES.map((name) => [name, readFileSync(join(PASSED, d, "horses", about.folder, name))]) };
  });
}

function propose(all) {
  const run = (program, ...args) => execFileSync(program, args, { cwd: REPO, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();
  run("git", "config", "user.name", "github-actions[bot]");
  run("git", "config", "user.email", "41898282+github-actions[bot]@users.noreply.github.com");
  run("git", "checkout", "-B", BRANCH);
  for (const v of all) {
    for (const [name, bytes] of v.files) writeFileSync(join(REPO, "horses", v.folder, name), bytes);
    run("git", "add", "--", `horses/${v.folder}`);
    run("git", "commit", "-m", `${v.horse.name}: ${v.first ? "its first code" : "a new version of its code"}`);
  }
  // Last week's, if nobody merged it, is replaced.
  run("git", "push", "--force", "origin", BRANCH);
  const text = join(REPO, "target/agent/pull-request.txt");
  writeFileSync(text, body(all));
  const title = `Horses' code of the week: ${all.map((v) => v.horse.name).join(", ")}`;
  const open = run("gh", "pr", "list", "--head", BRANCH, "--base", "develop", "--state", "open", "--json", "number", "--jq", ".[0].number // empty");
  if (open) run("gh", "pr", "edit", open, "--title", title, "--body-file", text);
  else run("gh", "pr", "create", "--base", "develop", "--head", BRANCH, "--title", title, "--body-file", text);
  // A pull request opened by a job doesn't start the checks by itself.
  run("gh", "workflow", "run", "check.yml", "--ref", BRANCH);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const all = versions();
  if (process.argv[2] === "--show") console.log(body(all));
  else if (all.length) propose(all);
  else console.log("No version passed: nothing to propose.");
}
