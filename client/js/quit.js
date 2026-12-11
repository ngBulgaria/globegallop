// Leaving the game for the main menu: the ✕ beside settings and sound (or
// Esc), and "Back to the menu" on the rotate screen. A ride asks first, so a
// stray tap doesn't cost a streak; watching just ends. From a race with
// others you get back to its room.

import { app, $ } from "./app.js";
import { typing } from "./input.js";
import { leaveOnline } from "./connection.js";
import { useOfflineGame } from "./world.js";
import { resetRace } from "./race.js";
import { saveBest } from "./hud.js";
import { cancelStart, refreshProfile, showLobby } from "./lobby.js";
import { goHome } from "./menu.js";
import { backToRoom, inRoom } from "./room.js";

/// After a ride the server saves your km within a moment of the connection
/// closing; then the menu asks for your new place.
const SAVED_AFTER_MS = 1000;

/// The question is on screen (offline the game pauses meanwhile).
export const quitOpen = () => !$("quit").hidden;

/// Ends the ride (or watching) and shows the menu. Online, the server keeps
/// the rider for its reconnect grace: riding again within it carries on.
export function leaveGame() {
  if (!app.started) return;
  if (inRoom()) app.socket = null; // the room's: it says goodbye itself
  leaveOnline();
  endGame();
  goHome();
  // An update that waited for the ride to end.
  if (!$("update-ready").hidden) location.reload();
}

/// The game's screen makes way for the menu, on the page that was open.
export function endGame() {
  saveBest(); // offline progress too, before the game it comes from goes
  app.started = false;
  app.watchMode = false;
  app.following = null;
  app.tips.stop();
  app.input.releaseAll();
  resetRace();
  useOfflineGame(); // the scene behind the menu
  for (const id of ["quit", "hud", "touch", "watchbar", "standings"]) $(id).hidden = true;
  $("feed").replaceChildren();
  showLobby();
  setTimeout(refreshProfile, SAVED_AFTER_MS);
}

/// ✕: out of the game, to where it was started from.
export function quitGame() {
  if (!app.started) return;
  if (inRoom()) backToRoom();
  else leaveGame();
}

function askToQuit() {
  if (!app.started) return;
  if (app.watchMode) quitGame();
  else {
    $("quit-title").textContent = inRoom() ? "Leave the race?" : "Back to the menu?";
    $("quit-text").textContent = inRoom() ? "This ends your race: you go back to the room."
      : app.race ? "This ends your race." : "This ends your ride and your streak.";
    $("quit").hidden = !$("quit").hidden;
  }
}

export function setupQuit() {
  $("hud-quit").addEventListener("click", askToQuit);
  $("quit-yes").addEventListener("click", quitGame);
  $("quit-no").addEventListener("click", () => ($("quit").hidden = true));
  $("quit").addEventListener("pointerdown", (e) => {
    if (e.target === $("quit")) $("quit").hidden = true; // tap outside the box
  });
  $("rotate-quit").addEventListener("click", () => cancelStart() || quitGame());
  addEventListener("keydown", (e) => {
    if (e.code === "Escape" && !e.repeat && !typing(e)) askToQuit();
  });
}
