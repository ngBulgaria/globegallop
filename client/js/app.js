// The game page's shared state, in one place: the parts the modules share
// (the game, the connection, what the player is doing) and the services
// main.js creates once (renderer, sound, input, settings, account, tips).
// Anything only one module needs stays in that module.
//
// URL options: ?offline (skip the server), ?seed=N, ?bots=N
// (offline only), ?race=LAPSxKM (an offline race, e.g. 3x3; ?seed= picks the
// track, else a new one every time), ?debug (FPS counter), ?aa=0 (no edge
// smoothing), ?worker=0 (the world built in the page), ?ground=first (the
// ground drawn before what stands on it), ?rays=0 and ?tone=0 (High without
// sun rays, without the regions' colour tone), ?tv (the broadcast: airace.fun's
// Watch page shows the race on now in a frame, tv.js).

export const $ = (id) => document.getElementById(id);

const params = new URLSearchParams(location.search);
const race = /^(\d+)x(\d+)$/.exec(params.get("race") ?? "");
export const options = {
  seed: (parseInt(params.get("seed") ?? "", 10) || 1) >>> 0,
  botCount: Math.max(0, Math.min(30, parseInt(params.get("bots") ?? "7", 10) || 0)),
  botLevel: params.get("level") ?? "medium", // offline races: easy, medium, hard
  fixedSeed: params.has("seed"),
  race: race && { laps: Number(race[1]), km: Number(race[2]) },
  forceOffline: params.has("offline") || race !== null,
  debug: params.has("debug"),
  antialias: params.get("aa") !== "0", // ?aa=0: no edge smoothing (M25 A, to compare on phones)
  groundFirst: params.get("ground") === "first", // ?ground=first: the ground drawn before what stands on it, to compare (M48 E)
  rays: params.get("rays") !== "0", // ?rays=0: no sun rays on High (M48 F)
  tone: params.get("tone") !== "0", // ?tone=0: no colour tone by region on High (M48 F)
  worker: params.get("worker") !== "0", // ?worker=0: the world built in the page, not the chunk worker (M25 D2)
  // ?tv#race=CODE: watch that race from the broadcast cameras, nothing else (M30 E3); #replay=ID, #highlights=ID: a past one (M36 B)
  tv: params.has("tv"),
};

/// What is kept on the device (storage.js) or in this tab (sessionStorage).
export const KEYS = {
  best: "gallop.best_m", // most progress seen on this device (a stat)
  progress: "gallop.progress_m", // offline progress (online it's on the account)
  bestStreak: "gallop.best_streak",
  session: "gallop.session", // sessionStorage: the rider to resume
  room: "gallop.room", // sessionStorage: the place in a race room to get back
  name: "gallop.name", // display name typed in the lobby
  updateReload: "gallop.update_reload", // sessionStorage: when we last reloaded for a new version
  resume: "gallop.resume", // sessionStorage: reloaded for a new version mid-ride: { at, watch }
  iosHint: "gallop.ios_hint", // "hidden": the iPhone install hint was closed
};

/// While the server updates (it hands our rider to the next one).
export const UPDATING_MESSAGE = "Updating, back in a moment…";

export const coarsePointer = matchMedia("(pointer: coarse)");
export const portraitPhone = matchMedia("(orientation: portrait) and (pointer: coarse)");
/// A phone on its side: little height, so the standings are shorter (game.css
/// uses the same query).
export const shortPhone = matchMedia("(pointer: coarse) and (max-height: 500px)");
/// Running installed (from the home screen), not in a browser tab.
export const installed = matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;

export const app = {
  // Services, set once by main.js.
  renderer: null,
  sound: null,
  input: null,
  settings: null,
  account: null,
  tips: null,

  /// The WASM Game being played or watched (offline, or online through
  /// the server), and what the renderer knows of its world (world.js).
  game: null,
  world: null,
  worldKey: "",

  /// The race as of this frame (race.js), or null on the endless road.
  race: null,

  /// A past race watched again (replay.js): playing, its speed and moments.
  replay: null,

  /// The open WebSocket while online (connection.js).
  socket: null,
  connection: "offline", // "offline" | "online" | "lost"
  /// The server wants a newer client and reloading didn't bring one.
  outdated: false,
  /// The server said it is updating: reconnecting to the next one.
  updating: false,

  /// Riding or watching (else in the lobby), and getting there.
  started: false,
  starting: false,
  /// performance.now() when the ride started (riding tips).
  rideStartedAt: 0,
  /// The display name chosen in the lobby (undefined: a made-up one).
  playerName: undefined,

  /// Watching others ("Spectate") rather than riding (watch.js).
  watchMode: false,
  /// The broadcast's frame is scrolled out of sight (tv.js).
  unseen: false,
  /// Following the leader automatically (else a rider picked with ◀ ▶).
  watchAuto: true,
  /// The rider picked by name: { id, name, until (ms), seen }. Kept until
  /// they leave (or turn out not to be there), then back on the leader.
  following: null,
};
