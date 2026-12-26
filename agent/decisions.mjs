// A horse's decisions.md: what its model did with it, version by version, newest first. The model reads it before each new
// version, and it is part of the pull request, so people can follow it too (pure: text in, text out).
import { racedText } from "./prompt.mjs";

/** How much of it a model is shown, newest first, in letters. */
const SHOWN = 24_000;

/** The model's words can't start a heading of their own: entries are told apart by theirs. */
const plain = (text) => text.trim().replace(/^(\s*)#+\s*/gm, "$1");

/**
 * One version's entry. date: "2026-12-26"; horse: horse.json; first: it had no code before; changes, notes: the model's words;
 * failed: why its earlier tries that week weren't good enough, a line each; before, after: the riding test's JSON.
 */
export function entry({ date, horse, first, changes, notes, failed, before, after }) {
  const settings = Object.entries(horse.settings ?? {}).map(([k, v]) => `${k} ${v}`).join(", ");
  return [
    `## ${date}${first ? ", its first code" : ""}`,
    "",
    ...(first ? [`Until now it rode by the prebuilt strategy ${horse.strategy}${settings ? ` (${settings})` : ""}.`, ""] : []),
    "**What changed and why**",
    "",
    plain(changes) || "(It didn't say.)",
    "",
    "**Learned, and to try next**",
    "",
    plain(notes) || "(It didn't say.)",
    "",
    "**Riding test**, on the same roads",
    "",
    `- Before: ${racedText(before.raced)}`,
    `- After: ${racedText(after.raced)}`,
    ...failed.map((why, k) => `- Try ${k + 1} wasn't good enough: ${why}`),
    "",
  ].join("\n");
}

/** The file with this entry on top. */
export function withEntry(old, horse, text) {
  const head = `# Decisions of ${horse.name}\n\nAn AI model writes this horse's code, a new version at most once a week. What it decided on the way, newest first.\n`;
  const at = old.indexOf("\n## ");
  return `${head}\n${text}${at < 0 ? "" : old.slice(at)}`;
}

/** What the model is shown of it: whole entries, the newest ones, as many as fit. */
export function recent(file, most = SHOWN) {
  const [, ...entries] = file.split(/^(?=## )/m);
  let shown = "";
  for (const e of entries) {
    if (shown && shown.length + e.length > most) return `${shown}(Older versions left out.)`;
    shown += e;
  }
  return shown.trim();
}
