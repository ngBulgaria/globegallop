// Keyboard + touch/mouse input, combined into { steer, buttons }.
// The horse always runs at full speed; you pump the brake to slow down.
//
// Keyboard (defaults; players can rebind them, see settings.js): ←/→ or
// A/D steer, ↓ or S brake (one step per press: tap again for more), J (or
// Space) jump, K kick, M magic.
// Touch (M15 F, replaced the joystick): ◀ ▶ bottom left; KICK, JUMP,
// MAGIC and BRAKE bottom right, so you can brake while steering. Anywhere
// low on the arrows' side of the screen steers: left of the gap between the
// arrows steers left, right of it steers right, and sliding the thumb across
// switches. The action buttons count once per tap.
//
// The buttons are shown on desktop too, lighting up while their key is
// held. Every finger is tracked by its pointerId, so steering and pressing
// a button at once works.

import { app } from "./app.js";
import { DEFAULT_KEYS } from "./settings.js";

// Key codes per action (see setKeys).
let KEYS = DEFAULT_KEYS;
let GAME_KEYS = new Set();
const INPUT_ACTIONS = ["left", "right", "brake", "jump", "kick", "magic"];

// What the spells look like in the HUD (names as in Game.player_spell).
export const SPELLS = {
  shield: { icon: "🛡️", label: "SHIELD", cast: "Shield up!" },
  thunder: { icon: "⚡", label: "THUNDER", cast: "Thunder Kick ready!" },
  wind: { icon: "💨", label: "WIND", cast: "Wind Gallop!" },
  vine: { icon: "🌿", label: "VINE", cast: "Vine dropped!" },
  rocket: { icon: "🚀", label: "ROCKET", cast: "Rocket away!" },
};

// Button bits, as in shared `Input`.
export const KICK = 1;
export const JUMP = 2;
export const MAGIC = 4;
export const BRAKE = 8;
/// Buttons that count once per press (keys and on-screen buttons alike).
const BUTTON_BITS = { kick: KICK, jump: JUMP, magic: MAGIC, brake: BRAKE };

/// A finger counts as steering if it lands in the lower part of the
/// screen (this share of its height) on the arrows' side.
const STEER_ZONE = 0.55;

export class Input {
  /// elements: { left, right, brake, kick, jump, magic }
  constructor({ surface, elements }) {
    this.keys = new Set();
    this.el = elements;
    this.pressed = 0; // buttons pressed since the last read()
    this.buttonPointers = new Map(); // pointerId -> button name
    this.steerPointers = new Map(); // pointerId -> -1 (left) or +1 (right)
    this.setKeys(DEFAULT_KEYS);

    addEventListener("keydown", (e) => {
      // In the menu the keys work the menu (Space presses a button).
      if (!app.started || !GAME_KEYS.has(e.code) || typing(e)) return;
      e.preventDefault();
      this.keys.add(e.code);
      if (e.repeat) return;
      for (const name of Object.keys(BUTTON_BITS)) {
        if (KEYS[name]?.includes(e.code)) this.pressed |= BUTTON_BITS[name];
      }
    });
    addEventListener("keyup", (e) => this.keys.delete(e.code));
    // Losing focus means we miss keyup/pointerup events: release everything.
    addEventListener("blur", () => this.releaseAll());
    document.addEventListener("visibilitychange", () => this.releaseAll());

    surface.addEventListener("pointerdown", (e) => this.pointerDown(e));
    surface.addEventListener("pointermove", (e) => this.pointerMove(e));
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
      surface.addEventListener(type, (e) => this.pointerUp(e));
    }
    surface.addEventListener("contextmenu", (e) => e.preventDefault());
  }

  pointerDown(e) {
    e.preventDefault();
    e.target.setPointerCapture?.(e.pointerId);
    const button = Object.keys(BUTTON_BITS).find((name) => hit(this.el[name], e));
    if (button) {
      this.buttonPointers.set(e.pointerId, button);
      this.pressed |= BUTTON_BITS[button];
      return;
    }
    const side = this.steerSide(e);
    if (side) this.steerPointers.set(e.pointerId, side);
  }

  /// A steering finger sliding across the gap switches sides.
  pointerMove(e) {
    if (!this.steerPointers.has(e.pointerId)) return;
    const side = this.steerSide(e, true);
    if (side) this.steerPointers.set(e.pointerId, side);
  }

  pointerUp(e) {
    this.buttonPointers.delete(e.pointerId);
    this.steerPointers.delete(e.pointerId);
  }

  /// -1 or +1 for a finger at `e` steering, or 0 if it isn't on the
  /// arrows' side of the screen (low enough, unless it is already steering).
  steerSide(e, steering = false) {
    const { left, right } = this.el;
    if (!left || left.offsetParent === null) return 0; // hidden
    const a = left.getBoundingClientRect();
    const b = right.getBoundingClientRect();
    const gap = (a.right + b.left) / 2;
    const onLeftHalf = gap < innerWidth / 2;
    const sameHalf = onLeftHalf ? e.clientX < innerWidth / 2 : e.clientX >= innerWidth / 2;
    if (!steering && (!sameHalf || e.clientY < innerHeight * (1 - STEER_ZONE))) return 0;
    return e.clientX < gap ? -1 : 1;
  }

  /// Uses new key bindings ({ action: [codes] }, as in settings.js).
  setKeys(keys) {
    KEYS = keys;
    GAME_KEYS = new Set(INPUT_ACTIONS.flatMap((a) => keys[a] ?? []));
    this.releaseAll();
  }

  releaseAll() {
    this.keys.clear();
    this.buttonPointers.clear();
    this.steerPointers.clear();
  }

  /// Steering right now: -1, 0 or +1 (also used to preview where a kick
  /// would go).
  steer() {
    let steer = (this.held("right") ? 1 : 0) - (this.held("left") ? 1 : 0);
    for (const side of this.steerPointers.values()) steer += side;
    return Math.max(-1, Math.min(1, steer));
  }

  held(name) {
    return (KEYS[name] ?? []).some((c) => this.keys.has(c));
  }

  /// Input for one tick; button presses are returned once.
  read() {
    const buttons = this.pressed;
    this.pressed = 0;
    return { steer: this.steer(), buttons };
  }

  /// The MAGIC button pulses once (a spell was just picked up).
  spellPicked() {
    const el = this.el.magic;
    el.classList.remove("fresh");
    void el.offsetWidth; // restart the animation
    el.classList.add("fresh");
  }

  /// Called every frame: lights the arrows and buttons; kick/jump dim
  /// while they can't be used; BRAKE glows while the brake is on
  /// (`braking`); MAGIC shows the held `spell` (a name from SPELLS, or null).
  update({ canKick, canJump, spell, canCast, braking }) {
    const steer = this.steer();
    this.el.left.classList.toggle("down", steer < 0);
    this.el.right.classList.toggle("down", steer > 0);
    for (const name of Object.keys(BUTTON_BITS)) {
      const isDown = this.held(name) || [...this.buttonPointers.values()].includes(name);
      this.el[name].classList.toggle("down", isDown);
    }
    this.el.brake.classList.toggle("on", braking);
    this.el.kick.classList.toggle("cooling", !canKick);
    this.el.jump.classList.toggle("cooling", !canJump);
    const magic = this.el.magic;
    if (magic.dataset.spell !== (spell ?? "")) {
      magic.dataset.spell = spell ?? "";
      setText(magic.querySelector(".spell-icon"), spell ? SPELLS[spell].icon : "✦");
      setText(magic.querySelector(".spell-name"), spell ? SPELLS[spell].label : "MAGIC");
    }
    magic.classList.toggle("empty", !spell);
    magic.classList.toggle("cooling", Boolean(spell) && !canCast);
  }
}

function setText(el, text) {
  if (el.textContent !== text) el.textContent = text;
}

function hit(el, e) {
  if (!el || el.offsetParent === null) return false; // hidden
  const r = el.getBoundingClientRect();
  const pad = 10; // forgiving touch target
  return (
    e.clientX >= r.left - pad && e.clientX <= r.right + pad &&
    e.clientY >= r.top - pad && e.clientY <= r.bottom + pad
  );
}

/// Is a key event going to a text field (the profile's name box)?
export function typing(e) {
  return e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
}
