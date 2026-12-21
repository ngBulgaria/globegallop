// Game client. Tapping "ride" connects to the server (/ws) and joins the
// shared world; if the server can't be reached or is full, it falls back to
// an offline game with bots and checks in the background whether it can
// join. Either way the WASM `Game` runs the fixed-tick logic and rendering
// interpolates between ticks. "Spectate" in the menu follows the best
// rider instead (a spectator connection online, a bots-only game offline).
//
// This file only wires the parts together, in order: the shared state is
// app.js (URL options there too); each part's job is in its own header.

import init from "../pkg/gallop_shared.js";
import { app, $, coarsePointer, options } from "./app.js";
import { Renderer } from "./render.js";
import { Sound } from "./audio.js";
import { Input } from "./input.js";
import { Account } from "./account.js";
import { Settings, keyLabel } from "./settings.js";
import { Tips } from "./tips.js";
import { offlineGame, worldOf } from "./world.js";
import { setupSound, applySettings } from "./controls.js";
import { setupConnection } from "./connection.js";
import { setupHud } from "./hud.js";
import { setupWatch } from "./watch.js";
import { setupQuit } from "./quit.js";
import { setupRace } from "./race.js";
import { setupLobby, setupAccount, accountChanged, showConsent, resumeAfterUpdate } from "./lobby.js";
import { setupMenu } from "./menu.js";
import { setupFeatured } from "./featured.js";
import { setupRoom } from "./room.js";
import { setupUpdates } from "./updates.js";
import { startLoop } from "./loop.js";
import { setupTv } from "./tv.js";

try {
  await init();
} catch (err) {
  $("start-msg").textContent = "Sorry, this browser cannot run the game.";
  throw err;
}

// An offline game draws behind the start screen until we know more.
const first = offlineGame();
app.game = first.game;
app.world = worldOf(app.game);
app.worldKey = first.key;
try {
  app.renderer = new Renderer($("view"), app.world, { antialias: options.antialias, worker: options.worker });
} catch (err) {
  $("start-msg").textContent = "Sorry, this browser cannot show the game (it needs WebGL 2).";
  throw err;
}
app.sound = new Sound();
app.input = new Input({
  surface: $("view"),
  elements: {
    left: $("btn-left"),
    right: $("btn-right"),
    brake: $("btn-brake"),
    kick: $("btn-kick"),
    jump: $("btn-jump"),
    magic: $("btn-magic"),
  },
});

setupSound();
setupConnection();
setupHud();
setupWatch();
setupQuit();
setupRace();

app.account = new Account({ onChange: accountChanged, needConsent: () => showConsent(true) });
app.settings = new Settings({
  account: app.account, onChange: applySettings, graphicsNow: () => app.renderer.look.name,
});
app.tips = new Tips({ el: $("tip"), settings: app.settings, keyLabel, touch: () => coarsePointer.matches });
applySettings(app.settings.values);
setupAccount();
setupLobby();
setupRoom();
setupFeatured();
setupMenu();
setupUpdates();
setupTv();
startLoop();
resumeAfterUpdate();
