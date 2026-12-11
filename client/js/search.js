// Find a rider to watch by name (user request, Dec 2026): a text box with
// up to 6 suggestions as you type, players and bots alike (bots marked ™),
// and "Nobody by that name" once nothing matches. Used in the lobby and in
// the watch bar. Matching ignores case and accents; names starting with
// what you typed come first, then names with a word starting with it, then
// names containing it anywhere.

const MAX_SHOWN = 6;

/// Lower case without accents: "Élan" and "elan" match.
export function fold(text) {
  return text.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
}

/// The riders matching `query`, best first. entries: [{ id, name, bot }]
/// with `name` as shown (without ™).
export function matches(entries, query, max = MAX_SHOWN) {
  const q = fold(query.trim());
  if (!q) return [];
  const found = [];
  for (const e of entries) {
    const name = fold(e.name);
    const at = name.indexOf(q);
    if (at < 0) continue;
    const rank = at === 0 ? 0 : name.includes(` ${q}`) ? 1 : 2;
    found.push({ e, rank });
  }
  found.sort(
    (a, b) => a.rank - b.rank || Number(a.e.bot) - Number(b.e.bot) || a.e.name.localeCompare(b.e.name) || a.e.id - b.e.id,
  );
  return found.slice(0, max).map((f) => f.e);
}

export class NameSearch {
  /// input: the text box; list: the element suggestions go in; entries():
  /// the riders to search (may return a promise); onPick(entry).
  constructor({ input, list, entries, onPick }) {
    this.input = input;
    this.list = list;
    this.entries = entries;
    this.onPick = onPick;
    this.shown = []; // the suggestions on screen
    this.active = 0; // the highlighted one (arrow keys, Enter)
    this.known = []; // the last entries we got
    this.asked = 0; // a counter, so a slow answer can't replace a newer one
    input.setAttribute("autocomplete", "off");
    input.setAttribute("role", "combobox");
    input.setAttribute("aria-autocomplete", "list");
    input.addEventListener("focus", () => this.refresh());
    input.addEventListener("input", () => this.refresh());
    input.addEventListener("keydown", (e) => this.key(e));
    // Close a moment after leaving the box, so a tap on a suggestion lands.
    input.addEventListener("blur", () => setTimeout(() => this.close(), 150));
    list.addEventListener("pointerdown", (e) => e.preventDefault()); // keep the focus
    list.addEventListener("click", (e) => {
      const item = e.target.closest("[data-index]");
      if (item) this.pick(Number(item.dataset.index));
    });
  }

  /// Gets the riders again and shows what matches the box.
  async refresh() {
    const ask = ++this.asked;
    this.render(); // at once from what we know
    let entries;
    try {
      entries = await this.entries();
    } catch {
      return;
    }
    if (ask !== this.asked || !Array.isArray(entries)) return;
    this.known = entries;
    this.render();
  }

  render() {
    const query = this.input.value;
    this.shown = matches(this.known, query);
    this.active = Math.min(this.active, Math.max(0, this.shown.length - 1));
    this.list.replaceChildren();
    if (!query.trim() || document.activeElement !== this.input) {
      this.list.hidden = true;
      return;
    }
    if (this.shown.length === 0) {
      const none = document.createElement("li");
      none.className = "none";
      none.textContent = "Nobody by that name";
      this.list.append(none);
    }
    this.shown.forEach((e, i) => {
      const li = document.createElement("li");
      li.dataset.index = String(i);
      li.textContent = e.bot ? `${e.name}™` : e.name;
      li.classList.toggle("active", i === this.active);
      li.setAttribute("role", "option");
      this.list.append(li);
    });
    this.list.hidden = false;
  }

  key(e) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!this.shown.length) return;
      const step = e.key === "ArrowDown" ? 1 : -1;
      this.active = (this.active + step + this.shown.length) % this.shown.length;
      this.render();
    } else if (e.key === "Enter") {
      e.preventDefault();
      this.pick(this.active);
    } else if (e.key === "Escape") {
      e.preventDefault();
      this.input.value = "";
      this.input.blur();
    }
    e.stopPropagation(); // not game keys
  }

  pick(index) {
    const entry = this.shown[index];
    if (!entry) return;
    this.input.value = "";
    this.input.blur();
    this.close();
    this.onPick(entry);
  }

  close() {
    this.list.hidden = true;
    this.active = 0;
  }
}
