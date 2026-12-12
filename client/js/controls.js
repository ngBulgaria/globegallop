// Settings put to use: key bindings (the controls and every hint that
// names a key), volume, left-handed layout, vibration, graphics; and the
// mute button.

import { app, $ } from "./app.js";
import { keyLabel } from "./settings.js";
import { typing } from "./input.js";

const muteButton = $("mute");
let muteKey = "N"; // shown in the mute button's tooltip; follows the bindings

function showMuted() {
  const sound = app.sound;
  muteButton.textContent = sound.muted ? "🔇" : "🔊";
  muteButton.title = `${sound.muted ? "Sound off" : "Sound on"}${muteKey ? ` (${muteKey})` : ""}`;
  muteButton.classList.toggle("off", sound.muted);
}

/// The mute button and key, and unlocking audio on the first touch.
export function setupSound() {
  const sound = app.sound;
  showMuted();
  muteButton.addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    sound.unlock();
    sound.toggleMuted();
    showMuted();
  });
  // Some browsers (older iOS) only unlock audio on a touchend or click.
  for (const type of ["touchend", "click"]) addEventListener(type, () => sound.ctx && sound.unlock(), { passive: true });
  addEventListener("keydown", (e) => {
    if (app.settings.keys.sound.includes(e.code) && !e.repeat && app.started && !typing(e)) {
      sound.toggleMuted();
      showMuted();
    }
  });
}

/// Settings changed (or loaded): keys, volume, layout.
export function applySettings(values) {
  applyKeys(values.keys);
  app.sound.setVolume(values.volume);
  document.body.classList.toggle("left-handed", values.leftHanded);
  app.renderer.setGraphics(values.graphics);
}

/// A short vibration, if the player allows it (Android; iPhones can't).
export function buzz(ms) {
  if (app.settings.values.vibrate) navigator.vibrate?.(ms);
}

/// New key bindings: the controls use them and every hint shows them.
function applyKeys(keys) {
  app.input.setKeys(keys);
  const first = (action) => keyLabel(keys[action][0]) || "—";
  const both = (action) => keys[action].map(keyLabel).join("/") || "—";
  const buttons = { "btn-kick": "kick", "btn-jump": "jump", "btn-magic": "magic", "btn-left": "left",
    "btn-right": "right", "btn-brake": "brake" };
  for (const [id, action] of Object.entries(buttons)) {
    $(id).querySelector(".key").textContent = keyLabel(keys[action][0]);
  }
  $("howto-keys").textContent =
    `${both("left")} / ${both("right")} steer; tap ${both("brake")} to slow down (each tap takes a bit more off, ` +
    `then you speed up again). ${both("kick")} kick, ${both("jump")} jump, ${both("magic")} casts your spell, ` +
    `${both("sound")} sound on/off, Esc back to the menu.`;
  $("watch-keys").textContent = `${first("left")} ${first("right")} pick a rider · ↑ leader · / find · Esc menu`;
  $("watch-prev").title = `Previous rider (${first("left")})`;
  $("watch-next").title = `Next rider (${first("right")})`;
  $("watch-best").title = "Follow the leader (↑)";
  muteKey = keyLabel(keys.sound[0]);
  showMuted();
}
