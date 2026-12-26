// Makes a pull request of each version that passed (target/agent/passed/, from agent.mjs): a horse has a branch of its own from
// develop, so each is merged or refused by itself. Only a person merges. Runs apart from the models' code, as it may write to the
// repository.
//
//   node agent/pull-request.mjs            on GitHub, with GH_TOKEN
//   node agent/pull-request.mjs --show     only prints what they would say
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { racedText, reportText } from "./prompt.mjs";

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..");
const PASSED = join(REPO, "target/agent/passed");
/** All a version may bring. */
const FILES = ["ride.rs", "decisions.md"];

/** A model's words as they are: in a block nothing in them links, mentions anybody or ends the block. */
const quoted = (text) => "````text\n" + text.trim().replaceAll("````", "'''") + "\n````";

/** The pull request's title. `v`: the version's about.json. */
export const title = (v) => `${v.horse.name} (${v.number}): ${v.first ? "its first code" : "a new version of its code"}`;

/** The pull request's text. */
export function body(v) {
  return [
    "Written by the AI model that has this horse. It passed the riding test on new roads, on which the version before was measured too. " +
      "The words in the blocks are the model's own.",
    "",
    "**Read the code before merging:** it runs in the game's server. To refuse it, close this: the horse rides on as it is.",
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

const run = (program, ...args) =>
  execFileSync(program, args, { cwd: REPO, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();

/** One horse's, on a branch from `base`. */
function propose(v, base) {
  const branch = `horses/${v.folder}`;
  run("git", "checkout", "--quiet", "-B", branch, base);
  for (const [name, bytes] of v.files) writeFileSync(join(REPO, "horses", v.folder, name), bytes);
  run("git", "add", "--", `horses/${v.folder}`);
  run("git", "commit", "--quiet", "-m", title(v));
  // Its last one, if nobody merged it, is replaced.
  run("git", "push", "--quiet", "--force", "origin", branch);
  const text = join(REPO, "target/agent/pull-request.txt");
  writeFileSync(text, body(v));
  const open = run("gh", "pr", "list", "--head", branch, "--base", "develop", "--state", "open", "--json", "number", "--jq", ".[0].number // empty");
  if (open) run("gh", "pr", "edit", open, "--title", title(v), "--body-file", text);
  else run("gh", "pr", "create", "--base", "develop", "--head", branch, "--title", title(v), "--body-file", text);
  // A pull request opened by a job doesn't start the checks by itself.
  run("gh", "workflow", "run", "check.yml", "--ref", branch);
}

function proposeAll(all) {
  run("git", "config", "user.name", "github-actions[bot]");
  run("git", "config", "user.email", "41898282+github-actions[bot]@users.noreply.github.com");
  const base = run("git", "rev-parse", "HEAD");
  for (const v of all) {
    try {
      propose(v, base);
      console.log(`${title(v)}: proposed`);
    } catch (e) {
      // The other horses' still go out.
      console.error(`${title(v)}: ${e.message}`);
      process.exitCode = 1;
    }
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const all = versions();
  if (process.argv[2] === "--show") console.log(all.map((v) => `# ${title(v)}\n\n${body(v)}`).join("\n\n"));
  else if (all.length) proposeAll(all);
  else console.log("No version passed: nothing to propose.");
}
