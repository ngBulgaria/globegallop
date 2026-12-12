// New versions and installing (M12). The service worker (client/sw.js,
// served as /sw.js) keeps the game's files so it starts with no network;
// online the page loads the newest files, so it never reloads by itself
// (user, 2026-12-12; a new version taking over used to reload the lobby).
// Android browsers offer an install prompt we open from the lobby; iPhone
// Safari has none, so a hint says how.

import { app, $, KEYS, installed } from "./app.js";
import { load, save } from "./storage.js";
import { inRoom } from "./room.js";


/// The server runs a newer version: reload to get it. Returns false (and
/// doesn't reload) if we reloaded for this less than a minute ago, since
/// the browser evidently served the old files again: looping would lock the
/// player out.
export function updateRequired() {
  let last = 0;
  try {
    last = Number(sessionStorage.getItem(KEYS.updateReload)) || 0;
  } catch {}
  if (Date.now() - last < 60_000) {
    app.outdated = true;
    return false;
  }
  try {
    sessionStorage.setItem(KEYS.updateReload, String(Date.now()));
    // Riding (or watching): straight back in after the reload, with the same
    // rider (its token is kept too). A race room comes back by its address.
    if (app.started && !inRoom()) {
      sessionStorage.setItem(KEYS.resume, JSON.stringify({ at: Date.now(), watch: app.watchMode }));
    }
  } catch {}
  document.body.classList.remove("playing");
  $("start").hidden = false;
  $("start-msg").textContent = "A new version is available. Reloading…";
  setTimeout(() => location.reload(), 1500);
  return true;
}

export function setupUpdates() {
  setupServiceWorker();
  setupInstall();
}

/// A new worker installs and takes over in the background; the page,
/// loaded from the server, is already that version.
function setupServiceWorker() {
  if ("serviceWorker" in navigator) navigator.serviceWorker.register("sw.js").catch(() => {});
}

/// The install button (Android) and the iPhone hint (hidden with ✕, remembered).
function setupInstall() {
  let installPrompt = null;
  addEventListener("beforeinstallprompt", (e) => {
    e.preventDefault();
    installPrompt = e;
    $("install").hidden = installed;
  });
  addEventListener("appinstalled", () => {
    installPrompt = null;
    $("install").hidden = true;
  });
  $("install").addEventListener("click", async () => {
    if (!installPrompt) return;
    installPrompt.prompt();
    await installPrompt.userChoice.catch(() => {});
    installPrompt = null;
    $("install").hidden = true;
  });
  const ua = navigator.userAgent;
  const iOS = /iPad|iPhone|iPod/.test(ua) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const iOSSafari = iOS && !/CriOS|FxiOS|EdgiOS|OPiOS/.test(ua);
  $("ios-install").hidden = !iOSSafari || installed || load(KEYS.iosHint) === "hidden";
  $("ios-install-close").addEventListener("click", () => {
    save(KEYS.iosHint, "hidden");
    $("ios-install").hidden = true;
  });
}
