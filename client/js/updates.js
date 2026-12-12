// New versions and installing (M12). The service worker (client/sw.js,
// served as /sw.js) keeps the game's files so it starts with no network and
// updates in one piece. A new version taking over reloads the lobby at
// once; while riding or in a race room, a button offers it. Android browsers offer an install
// prompt we open from the lobby; iPhone Safari has none, so a hint says how.

import { app, $, KEYS, installed } from "./app.js";
import { load, save } from "./storage.js";
import { inRoom } from "./room.js";

let swRegistration = null; // the service worker, once registered
let reloadingForUpdate = false; // UpdateRequired: reload as soon as the new version is in

/// The server runs a newer version: reload to get it. Returns false (and
/// doesn't reload) if we reloaded for this less than a minute ago, since
/// the browser evidently served the old files again: looping would lock the
/// player out. With the service worker, the new version is fetched into its
/// cache before reloading.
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
  reloadingForUpdate = true;
  if (swRegistration) {
    // Fetch the new version into the cache first: the reload follows when
    // it takes over (controllerchange), or after 10 s anyway.
    swRegistration.update().catch(() => {});
    setTimeout(() => location.reload(), 10_000);
  } else {
    setTimeout(() => location.reload(), 1500);
  }
  return true;
}

export function setupUpdates() {
  setupServiceWorker();
  setupInstall();
}

function setupServiceWorker() {
  if ("serviceWorker" in navigator) {
    let controlled = Boolean(navigator.serviceWorker.controller);
    navigator.serviceWorker
      .register("sw.js")
      .then((r) => (swRegistration = r))
      .catch(() => {});
    navigator.serviceWorker.addEventListener("controllerchange", () => {
      // The first worker taking over is this very version: nothing to do.
      if (!controlled) {
        controlled = true;
        return;
      }
      if ((!app.started && !inRoom()) || reloadingForUpdate) location.reload();
      else $("update-ready").hidden = false;
    });
  }
  $("update-ready").addEventListener("click", () => location.reload());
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
