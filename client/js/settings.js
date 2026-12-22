// Settings (M14 D keys, M13 C the rest, M26 A graphics): key bindings,
// volume, vibration, left-handed layout, riding tips and graphics quality. Kept on this device (storage.js:
// only if the player accepted) and, when signed in, all of it on the
// account (PUT /account/settings), so it follows you to another device. On
// sign-in the account's copy wins; an account without settings gets this
// device's.

import { load, save, canSave, consent } from "./storage.js";
import { GRAPHICS } from "./graphics.js";

const STORAGE_KEY = "gallop.settings";
const SLOTS = 2; // keys per action
const SAVE_AFTER_MS = 500; // the account gets a change once nothing changed for this long

/// What can be bound, in panel order.
export const ACTIONS = [
  { id: "left", label: "Steer left" },
  { id: "right", label: "Steer right" },
  { id: "brake", label: "Brake (tap)" },
  { id: "kick", label: "Kick" },
  { id: "jump", label: "Jump" },
  { id: "magic", label: "Cast spell" },
  { id: "sound", label: "Sound on / off" },
];

export const DEFAULT_KEYS = {
  left: ["ArrowLeft", "KeyA"],
  right: ["ArrowRight", "KeyD"],
  brake: ["ArrowDown", "KeyS"],
  kick: ["KeyK"],
  jump: ["KeyJ", "Space"],
  magic: ["KeyM"],
  sound: ["KeyN"],
};

/// Keys that keep their own meaning (close, start, focus) and can't be bound.
const RESERVED = new Set(["Escape", "Tab", "Enter", "NumpadEnter", "MetaLeft", "MetaRight", "ContextMenu"]);

const ARROWS = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" };

/// A key code as shown to people: "KeyA" → "A", "ArrowLeft" → "←".
export function keyLabel(code) {
  if (!code) return "";
  if (ARROWS[code]) return ARROWS[code];
  const m = /^(Key|Digit)(.)$/.exec(code);
  if (m) return m[2];
  if (code.startsWith("Numpad")) return `Num ${code.slice(6)}`;
  return code
    .replace(/(Left|Right)$/, (side) => ` ${side === "Left" ? "L" : "R"}`)
    .replace(/([a-z])([A-Z])/g, "$1 $2");
}

/// Bindings from saved data: unknown actions dropped, bad codes ignored, a
/// key used twice kept by the first action. Actions missing from the save
/// get their default keys, but only keys no saved action uses (so a new
/// action never takes a key the player chose).
export function cleanKeys(raw) {
  const used = new Set();
  const out = {};
  const saved = (id) => (Array.isArray(raw?.[id]) ? raw[id] : null);
  const take = (id, list) => {
    for (const code of list) {
      const ok = typeof code === "string" && /^[A-Za-z0-9]{1,24}$/.test(code) && !RESERVED.has(code);
      if (ok && !used.has(code) && out[id].length < SLOTS) {
        used.add(code);
        out[id].push(code);
      }
    }
  };
  for (const { id } of ACTIONS) {
    out[id] = [];
    const list = saved(id);
    if (list) take(id, list);
  }
  for (const { id } of ACTIONS) {
    if (!saved(id)) take(id, DEFAULT_KEYS[id]);
  }
  return out;
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const $ = (id) => document.getElementById(id);

/// Everything but the keys, with their defaults. `learned`: tips the player
/// has learned (or seen often enough), as tip ids (see tips.js).
/// `graphics`: one of GRAPHICS (graphics.js).
export const DEFAULTS = { volume: 1, vibrate: true, leftHanded: false, tips: true, learned: [], graphics: "auto" };

/// Settings from saved data (this device or the account): unknown fields
/// dropped, bad values replaced by the defaults.
export function cleanSettings(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const bool = (v, d) => (typeof v === "boolean" ? v : d);
  const volume = Number.isFinite(r.volume) ? Math.round(Math.min(1, Math.max(0, r.volume)) * 20) / 20 : 1;
  const learned = Array.isArray(r.learned)
    ? [...new Set(r.learned.filter((t) => typeof t === "string" && /^[a-z]{1,16}$/.test(t)))].slice(0, 32)
    : [];
  return {
    keys: cleanKeys(r.keys),
    volume,
    vibrate: bool(r.vibrate, DEFAULTS.vibrate),
    leftHanded: bool(r.leftHanded, DEFAULTS.leftHanded),
    tips: bool(r.tips, DEFAULTS.tips),
    learned,
    graphics: GRAPHICS.includes(r.graphics) ? r.graphics : DEFAULTS.graphics,
  };
}

/// Whether this browser can vibrate (Android yes, iPhone no).
export const CAN_VIBRATE = typeof navigator.vibrate === "function";

/// Sends the newest value on once no newer one came for `wait` ms, one at a
/// time: a slider's every step isn't sent, and an older value never lands
/// after a newer one.
export class LatestSaver {
  constructor(send, wait) {
    this.send = send;
    this.wait = wait;
    this.next = null; // { value } not sent yet
    this.timer = null;
    this.busy = false;
  }

  /// Is something not saved yet?
  get waiting() {
    return this.busy || this.next !== null;
  }

  push(value) {
    this.next = { value };
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.flush(), this.wait);
  }

  /// Sends what is waiting now (after the one being sent).
  async flush() {
    clearTimeout(this.timer);
    this.timer = null;
    if (this.busy || !this.next) return;
    const { value } = this.next;
    this.next = null;
    this.busy = true;
    try {
      await this.send(value);
    } finally {
      this.busy = false;
    }
    if (this.timer === null) await this.flush();
  }

  /// Forgets what is waiting.
  drop() {
    clearTimeout(this.timer);
    this.timer = null;
    this.next = null;
  }
}

export class Settings {
  /// account: the lobby's Account; onChange(values) runs whenever anything
  /// changes; graphicsNow() names the level drawn now (shown beside Auto).
  constructor({ account, onChange, graphicsNow = () => "" }) {
    this.account = account;
    this.onChange = onChange;
    this.graphicsNow = graphicsNow;
    this.listening = null; // { action, slot } waiting for a key
    let saved = null;
    try {
      saved = JSON.parse(load(STORAGE_KEY) ?? "null");
    } catch {}
    this.values = cleanSettings(saved);
    this.saver = new LatestSaver((values) => account.saveSettings(values), SAVE_AFTER_MS);
    addEventListener("pagehide", () => this.saver.flush());

    $("settings-close").addEventListener("click", () => this.close());
    $("settings-reset").addEventListener("click", () => this.update({ keys: cleanKeys(DEFAULT_KEYS) }));
    $("settings").addEventListener("pointerdown", (e) => {
      if (e.target === $("settings")) this.close(); // tap outside the box
    });
    $("set-volume").addEventListener("input", (e) => this.update({ volume: Number(e.target.value) / 100 }));
    $("set-left").addEventListener("change", (e) => this.update({ leftHanded: e.target.checked }));
    $("set-vibrate").addEventListener("change", (e) => this.update({ vibrate: e.target.checked }));
    $("set-tips").addEventListener("change", (e) => this.update({ tips: e.target.checked }));
    $("set-graphics").addEventListener("change", (e) => this.update({ graphics: e.target.value }));
    $("set-tips-again").addEventListener("click", () => {
      this.update({ tips: true, learned: [] });
      this.render("Tips will show again.");
    });
    $("set-vibrate-row").hidden = !CAN_VIBRATE;
    // Capture phase: while the panel is open the game gets no keys (the
    // panel's own slider and checkboxes still do).
    addEventListener("keydown", (e) => this.keydown(e), true);
    addEventListener("keyup", (e) => this.isOpen && e.stopImmediatePropagation(), true);
  }

  get keys() {
    return this.values.keys;
  }

  get isOpen() {
    return !$("settings").hidden;
  }

  open() {
    this.listening = null;
    $("settings").hidden = false;
    this.render();
  }

  close() {
    this.listening = null;
    $("settings").hidden = true;
  }

  keydown(e) {
    if (!this.isOpen) return;
    if (e.code !== "Escape" && !this.listening && e.target instanceof HTMLInputElement) return;
    e.stopImmediatePropagation();
    if (e.repeat) return;
    if (e.code === "Escape") {
      e.preventDefault();
      if (this.listening) {
        this.listening = null;
        this.render();
      } else {
        this.close();
      }
      return;
    }
    if (!this.listening) return;
    e.preventDefault();
    const { action, slot } = this.listening;
    this.listening = null;
    if (e.code === "Backspace" || e.code === "Delete") {
      this.bind(action, slot, null);
    } else if (RESERVED.has(e.code)) {
      this.render(`${keyLabel(e.code)} can't be used.`);
    } else {
      this.bind(action, slot, e.code);
    }
  }

  /// Puts `code` (or nothing) in an action's slot; the key leaves any other action.
  bind(action, slot, code) {
    const keys = structuredClone(this.keys);
    if (code) {
      for (const id of Object.keys(keys)) keys[id] = keys[id].filter((c) => c !== code);
    }
    const list = keys[action];
    if (code) list[slot] = code;
    else list.splice(slot, 1);
    keys[action] = list.filter(Boolean);
    this.update({ keys: cleanKeys(keys) });
  }

  /// Changes some settings; saves and reports them if anything changed.
  update(patch) {
    const values = cleanSettings({ ...this.values, ...patch });
    const changed = !same(values, this.values);
    this.values = values;
    if (this.isOpen) this.render();
    if (!changed) return;
    this.saveLocal();
    if (this.account.signedIn) this.saver.push(values);
    this.onChange(values);
  }

  /// A tip was learned (tips.js); kept with the settings.
  learn(id) {
    if (!this.values.learned.includes(id)) this.update({ learned: [...this.values.learned, id] });
  }

  saveLocal() {
    save(STORAGE_KEY, JSON.stringify(this.values));
  }

  /// After signing in (or loading signed in): take the account's settings,
  /// or give it ours if it has none yet. A change of ours on its way there
  /// is newer than what it has.
  fromAccount(state) {
    if (!state.signed_in) return this.saver.drop();
    if (this.saver.waiting) return;
    if (state.settings && typeof state.settings === "object") {
      const values = cleanSettings(state.settings);
      if (!same(values, this.values)) {
        this.values = values;
        this.saveLocal();
        if (this.isOpen) this.render();
        this.onChange(values);
      }
    } else {
      this.saver.push(this.values);
    }
  }

  render(note = "") {
    const v = this.values;
    $("set-volume").value = String(Math.round(v.volume * 100));
    $("set-volume-value").textContent = `${Math.round(v.volume * 100)}%`;
    $("set-left").checked = v.leftHanded;
    $("set-vibrate").checked = v.vibrate;
    $("set-tips").checked = v.tips;
    $("set-graphics").value = v.graphics;
    $("set-graphics-now").textContent = v.graphics === "auto" ? `now ${this.graphicsNow()}` : "";
    const rows = $("settings-keys");
    rows.replaceChildren();
    for (const { id, label } of ACTIONS) {
      const row = document.createElement("div");
      row.className = "key-row";
      const name = document.createElement("span");
      name.textContent = label;
      row.append(name);
      for (let slot = 0; slot < SLOTS; slot++) {
        const button = document.createElement("button");
        button.type = "button";
        const waiting = this.listening?.action === id && this.listening.slot === slot;
        const code = this.keys[id][slot];
        button.className = `key-slot${waiting ? " waiting" : ""}${code ? "" : " empty"}`;
        button.textContent = waiting ? "press a key…" : code ? keyLabel(code) : "—";
        // A second key goes after the first, not into a gap.
        const target = code ? slot : Math.min(slot, this.keys[id].length);
        button.addEventListener("click", () => {
          this.listening = { action: id, slot: target };
          this.render();
        });
        row.append(button);
      }
      rows.append(row);
    }
    $("settings-note").textContent =
      note ||
      (this.listening
        ? "Press the new key · Backspace clears it · Esc cancels"
        : this.account.signedIn
          ? "Saved on this device and to your account."
          : canSave()
            ? "Saved on this device. Sign in to keep them on your account."
            : consent() === "no"
              ? "Not saved: you declined cookies, so settings last for this visit only."
              : "Kept for this visit; saved on this device once you accept cookies.");
  }
}
