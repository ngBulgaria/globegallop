// What this page keeps on the device, and the player's choice about it
// (M13 C, user decision: accept or decline). Accepted: settings, name, best
// scores and offline progress go to localStorage, and signing in (a session
// cookie) is allowed. Declined or not chosen yet: values live in memory for
// this visit only and sign-in is off. Choices made before accepting are
// written once the player accepts.
//
// Not covered: sessionStorage for the reconnect token and the update-reload
// guard. Both are needed for the game to work in this tab and are gone when
// the tab closes.

const CONSENT_KEY = "gallop.consent"; // "yes" or "no"
const PREFIX = "gallop.";

const memory = new Map(); // values kept for this visit when not saving

function readConsent() {
  try {
    const v = localStorage.getItem(CONSENT_KEY);
    return v === "yes" || v === "no" ? v : null;
  } catch {
    return null;
  }
}

let choice = readConsent();

/// "yes", "no", or null (not asked yet).
export function consent() {
  return choice;
}

/// Saving on this device is allowed.
export function canSave() {
  return choice === "yes";
}

/// Records the player's choice. Accepting writes what was kept in memory;
/// declining removes everything this game stored (the choice itself stays,
/// so the question isn't asked on every visit).
export function setConsent(value) {
  choice = value === "yes" ? "yes" : "no";
  try {
    if (choice === "yes") {
      for (const [k, v] of memory) localStorage.setItem(k, v);
      memory.clear();
    } else {
      for (let i = localStorage.length - 1; i >= 0; i--) {
        const k = localStorage.key(i);
        if (k?.startsWith(PREFIX) && k !== CONSENT_KEY) {
          memory.set(k, localStorage.getItem(k));
          localStorage.removeItem(k);
        }
      }
    }
    localStorage.setItem(CONSENT_KEY, choice);
  } catch {}
}

/// The stored string for `key`, or null.
export function load(key) {
  if (memory.has(key)) return memory.get(key);
  if (!canSave()) return null;
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/// Stores `value` (a string; null removes it): on the device if allowed,
/// else for this visit only.
export function save(key, value) {
  if (!canSave()) {
    if (value === null) memory.delete(key);
    else memory.set(key, String(value));
    return;
  }
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, String(value));
  } catch {}
}
