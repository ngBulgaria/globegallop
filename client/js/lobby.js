// Before a ride: the profile (display name, kept on this device; signing in
// locks it; a name someone else locked can't be used; your km and best
// streak), the cookie question, and starting a ride or spectating (full
// screen, sideways). The menu's pages are in menu.js.

import { clean_name } from "../pkg/gallop_shared.js";
import { app, $, options, KEYS, coarsePointer, portraitPhone } from "./app.js";
import { load, save, consent, setConsent } from "./storage.js";
import { joinOrRideOffline, leaveOnline } from "./connection.js";
import { formatKm } from "./format.js";
import { refreshFeatured } from "./featured.js";
import { resetRide, bests } from "./hud.js";
import { resetRace } from "./race.js";
import { openPage } from "./menu.js";
import { watchRider } from "./watch.js";
import { resetClock } from "./loop.js";
import { useGame } from "./world.js";

const nameInput = $("name-input");
let nameProblem = ""; // why the typed name can't be used ("": it can)

/// Rides, or spectates (`watch`); `target`: a rider picked by name in the
/// menu's search ({ id, name, bot }), followed once online.
export async function start(watch = false, target = null) {
  if (app.started || app.starting) return;
  app.starting = true;
  try {
    await join(watch, target);
  } catch (err) {
    if (!app.started) {
      app.watchMode = false;
      leaveOnline();
      showLobby(); // to try again
    }
    throw err; // shown (loop.js)
  } finally {
    app.starting = false;
  }
}

/// What `start` does, up to the game on the screen.
async function join(watch, target) {
  app.sound.unlock(); // inside the tap/key, as browsers require
  if (!watch && (await saveName())) {
    openPage("profile"); // where the problem is shown
    return;
  }
  app.watchMode = watch;
  app.watchAuto = true;
  app.following = null;
  resetRide();
  resetRace();
  nameInput.blur();
  app.game.set_player_name(app.playerName);
  goFullscreen();
  $("consent").hidden = true;
  $("ride").disabled = true;
  $("watch").disabled = true;
  if (!(await turnedSideways())) {
    app.watchMode = false;
    showLobby();
    return;
  }
  $("start-msg").textContent = "Connecting…";
  await joinOrRideOffline();
  showGame();
  if (!app.watchMode) app.tips.start(app.rideStartedAt);
  // Server ids mean nothing offline, so only online.
  if (app.watchMode && target && app.game.is_online) watchRider(target);
}

/// After reloading for a new version in the middle of a ride (updates.js):
/// straight back into it, with the same rider. Nobody tapped, so sound starts
/// with the first tap, and full screen waits for the next ride.
export function resumeAfterUpdate() {
  let resume = null;
  try {
    resume = JSON.parse(sessionStorage.getItem(KEYS.resume));
    sessionStorage.removeItem(KEYS.resume);
  } catch {}
  if (!resume || Date.now() - resume.at > 60_000) return;
  for (const kind of ["pointerdown", "keydown"]) {
    addEventListener(kind, () => app.sound.unlock(), { once: true, capture: true });
  }
  start(Boolean(resume.watch));
}

/// The menu makes way for the game.
function showGame() {
  app.started = true;
  app.rideStartedAt = performance.now();
  document.body.classList.add("playing");
  $("start").hidden = true;
  $("hud").hidden = false;
  $("touch").hidden = app.watchMode;
  $("watchbar").hidden = !app.watchMode;
  $("watch-find").hidden = true;
  resetClock();
}

/// The room's race starts (room.js): onto the grid, or spectating it. Nobody tapped just now,
/// so sound and full screen were asked for before (`getReady`); a phone held
/// upright shows "Rotate your phone" while the countdown runs.
export function startRace(game, key) {
  app.watchMode = game.watching;
  app.watchAuto = true;
  app.following = null;
  resetRide();
  resetRace();
  document.activeElement?.blur();
  $("consent").hidden = true;
  $("feed").replaceChildren(); // of the race before, if we stayed at its results
  useGame(game, key);
  showGame();
}

/// Ready for a race, inside the tap: browsers allow sound and full screen
/// only then.
export function getReady() {
  app.sound.unlock();
  goFullscreen();
}

/// Fullscreen + landscape lock where supported (Android); iOS ignores it.
/// Must be requested right away, inside the tap.
async function goFullscreen() {
  if (!coarsePointer.matches) return;
  try {
    await document.documentElement.requestFullscreen?.({ navigationUI: "hide" });
    await screen.orientation?.lock?.("landscape");
  } catch {}
}

/// The menu works both ways up, so the phone may turn freely again.
export function leaveFullscreen() {
  screen.orientation?.unlock?.();
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
}

/// While waiting for the phone to be turned: stops waiting.
let cancelTurning = null;

/// The game is played sideways: on a phone held upright, shows "Rotate your
/// phone" and waits, so the ride only starts once it can be steered.
/// Resolves to false if the player went back to the menu instead.
function turnedSideways() {
  if (!portraitPhone.matches) return Promise.resolve(true);
  return new Promise((resolve) => {
    const done = (turned) => {
      portraitPhone.removeEventListener("change", check);
      document.body.classList.remove("turning");
      cancelTurning = null;
      resolve(turned);
    };
    const check = () => {
      if (!portraitPhone.matches) done(true);
    };
    portraitPhone.addEventListener("change", check);
    cancelTurning = () => done(false);
    document.body.classList.add("turning");
  });
}

/// "Back to the menu" on the rotate screen before the ride has started.
/// Returns whether there was anything to stop.
export function cancelStart() {
  if (!cancelTurning) return false;
  cancelTurning();
  return true;
}

/// Back in the menu.
export function showLobby() {
  leaveFullscreen();
  document.body.classList.remove("playing");
  $("start").hidden = false;
  $("start-msg").textContent = "";
  $("ride").disabled = false;
  $("watch").disabled = false;
  if (consent() === null) showConsent(false);
  checkName();
}

// ---- Profile: name, km, best streak ---------------------------------------------

let lockCheck = 0; // timer for asking the server whether a name is locked

function setNameProblem(text) {
  nameProblem = text;
  nameHint(text);
  renderProfile();
}

function nameHint(text, good = false) {
  $("name-hint").textContent = text;
  $("name-hint").classList.toggle("good", good);
}

/// Whether the typed name is allowed (a hint says why not); a moment later,
/// whether a signed-in rider has locked it.
function checkName() {
  const account = app.account;
  const typed = nameInput.value.trim();
  const cleaned = typed ? clean_name(typed) : undefined;
  setNameProblem(typed && !cleaned ? "2-16 letters, numbers, spaces or - _ . ' (and nothing rude)" : "");
  clearTimeout(lockCheck);
  if (!cleaned || cleaned === account.state.name || options.forceOffline) return;
  lockCheck = setTimeout(async () => {
    const locked = await account.nameLocked(cleaned);
    if (!locked || nameInput.value.trim() !== typed || app.started) return;
    setNameProblem(account.signedIn
      ? "Someone else has locked that name."
      : "A signed-in rider has locked that name. Sign in if it's yours, or pick another.");
  }, 300);
}

/// Takes the typed name: kept on this device and, signed in, locked to the
/// account. Resolves to why it can't be used ("": fine).
export async function saveName() {
  if (nameProblem) return nameProblem;
  const typed = nameInput.value.trim();
  app.playerName = typed ? clean_name(typed) : undefined;
  const account = app.account;
  if (account.signedIn && app.playerName && app.playerName !== account.state.name) {
    const problem = await account.claimName(app.playerName);
    if (problem) {
      nameHint(problem); // not kept as nameProblem: trying again may work
      return problem;
    }
  }
  save(KEYS.name, app.playerName ?? null);
  return "";
}

/// Who you are: the button on the home page, and the profile's numbers. Km
/// are the account's when signed in, else this device's; knock-offs and
/// falls are only counted for accounts.
function renderProfile() {
  const { enabled, signed_in, progress_m, unseats, falls, places, created_at } = app.account.state;
  const best = bests();
  const name = clean_name(nameInput.value.trim());
  $("chip-name").textContent = name ?? "Guest rider";
  $("chip").classList.toggle("problem", nameProblem !== "");
  $("chip-sub").textContent = chipLine(name, best);
  $("stat-km").textContent = formatKm(signed_in ? progress_m ?? 0 : best.metres);
  $("stat-km-where").textContent = signed_in ? "on your account" : "on this device";
  for (const board of ["km", "unseats", "falls"]) {
    $(`place-${board}`).textContent = places?.[board] ? `#${places[board].toLocaleString("en")}` : "";
  }
  $("stat-unseats-row").hidden = $("stat-falls-row").hidden = !signed_in;
  $("stat-unseats").textContent = (unseats ?? 0).toLocaleString("en");
  $("stat-falls").textContent = (falls ?? 0).toLocaleString("en");
  $("stats-sign-in").hidden = signed_in || !enabled;
  $("stat-streak").textContent = String(Math.floor(best.streak));
  $("stat-since-row").hidden = !created_at;
  if (created_at) {
    $("stat-since").textContent =
      new Date(created_at * 1000).toLocaleDateString("en", { month: "long", year: "numeric" });
  }
}

/// Under your name on the home page: signed in, your place on the km
/// leaderboard; a guest's bests on this device.
function chipLine(name, best) {
  if (nameProblem) return "This name can't be used: pick another";
  const { signed_in, name: locked, progress_m, places } = app.account.state;
  if (signed_in) {
    const km = `${formatKm(progress_m ?? 0)} km`;
    if (places?.km) return `#${places.km.toLocaleString("en")} · ${km} ridden`;
    return locked ? "Ride to get on the leaderboard" : `${km} ridden · save a name to get a place`;
  }
  if (best.metres > 0 || best.streak > 0) {
    return `${formatKm(best.metres)} km ridden · best streak ${Math.floor(best.streak)}`;
  }
  return name ? "Your profile" : "Pick a name";
}

/// The profile page opens, or a ride ended: the account's numbers and places
/// may have changed.
export async function refreshProfile() {
  renderProfile();
  if (options.forceOffline) return;
  await app.account.load();
  renderProfile();
}

/// After signing in or out: show the locked name, or lock the typed one.
export async function accountChanged(state) {
  app.settings.fromAccount(state);
  refreshFeatured(); // your seat, or none now
  if (state.signed_in && state.name) nameInput.value = state.name;
  checkName();
  if (!state.signed_in || state.name) return;
  await saveName();
  await refreshProfile(); // the name may have put you on the leaderboard
}

// Cookies (storage.js): asked once in the menu; "Cookies…" in the
// settings asks again. `forSignIn`: shown because someone tried to sign in.
let consentForSignIn = false;
export function showConsent(forSignIn) {
  consentForSignIn = forSignIn;
  $("consent-why").hidden = !forSignIn;
  $("consent").hidden = false;
}

/// Settings buttons, the account's name and settings.
export function setupAccount() {
  const { account, settings } = app;
  // "Race yourself" on airace.fun, signed in there (client/airace/pages.js
  // raceLink): the Featured page, and their sign-in brought over (it asks there).
  const fromAirace = location.hash === "#featured=airace";
  if (fromAirace) history.replaceState(history.state, "", "#featured");
  if (!options.forceOffline) {
    account.load().then((state) => {
      if (state.signed_in && state.name) nameInput.value = state.name;
      settings.fromAccount(state);
      checkName();
      if (state.signed_in) refreshFeatured(); // your seat in the featured race
      else if (fromAirace && account.otherSite) account.fromOtherSite();
    });
  }
  $("open-settings").addEventListener("click", () => settings.open());
  $("hud-settings").addEventListener("click", () => settings.open());
}

/// The cookie question, the name box and Endless.
export function setupLobby() {
  setupConsent();
  nameInput.value = load(KEYS.name) ?? "";
  nameInput.addEventListener("input", checkName);
  checkName();
  $("name-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    nameInput.blur();
    if (await saveName()) return;
    await refreshProfile(); // a name puts you on the leaderboard
    nameHint("Saved.", true);
  });
  $("ride").addEventListener("click", () => start());
  if (options.race) $("ride").textContent = "Offline race"; // ?race=3x3
  $("ride").disabled = false;
  $("start-msg").textContent = "";
}

function setupConsent() {
  const { account, settings } = app;
  $("consent-yes").addEventListener("click", () => {
    setConsent("yes");
    settings.saveLocal();
    $("consent").hidden = true;
    if (consentForSignIn) account.consented(true);
  });
  $("consent-no").addEventListener("click", () => {
    setConsent("no");
    $("consent").hidden = true;
    if (account.signedIn) account.logout();
    account.consented(false);
  });
  $("set-cookies").addEventListener("click", () => {
    settings.close();
    showConsent(false);
  });
  if (consent() === null) showConsent(false);
}
