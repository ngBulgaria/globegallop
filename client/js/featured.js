// The featured race (M30 A) on the Featured page: the races to come, one every
// 30 minutes (FEATURED_EVERY_S), a seat in one (signed in; one at a time, until 10 minutes
// before its start), and the race on now to watch, or to ride with a seat.
// The server keeps the schedule (server/src/featured.rs, GET /featured); the
// race itself is a room like the others (room.js), which the server runs.

import { api } from "./account.js";
import { app, $, options } from "./app.js";
import { showFlash } from "./hud.js";
import { getReady } from "./lobby.js";
import { openPage, pageOpen } from "./menu.js";

const SHOWN = 6; // races listed until "All"
const ERRORS = {
  seats_closed: "The seats for that race are closed.",
  seats_full: "That race is full.",
  have_seat: "You have a seat in another race: give it up first.",
  no_seat: "You have no seat in that race.",
  signed_out: "Sign in on your Profile to take a seat.",
  bad_email: "That doesn't look like an email address.",
  not_your_email: "That isn't the address you signed in with: the reminder only goes to that one.",
  needs_consent: "A seat needs your consent to be shown on airace.fun.",
};
/// The seat's banners while riding the endless road, minutes before the start.
const BANNERS_AT_MIN = [10, 2];
/// How often the schedule is asked again (ms): signed in for the reminders,
/// for everybody while the Featured page is open.
const SEAT_POLL_MS = 60_000;

/// As last fetched: { now_ms, races, results, seat, live }, and the clock's
/// difference to ours.
let schedule = null;
let skew = 0;
let all = false;
let message = "";

/// The race we have a seat in (its id), if any.
export const mySeat = () => schedule?.seat ?? null;
/// That race, as the schedule has it.
const seatRace = () => schedule?.races.find((r) => r.id === mySeat()) ?? null;
/// Banners shown already: "race id:minutes".
const shown = new Set();
/// Races whose room we were taken into (once each: who leaves it stays out).
const called = new Set();

/// Now, by the server's clock (ms).
export const serverNow = () => Date.now() + skew;

/// Says why we are back on the Featured page (the featured room closed).
export function featuredMessage(text) {
  message = text;
  render();
}

/// Is a fresh schedule of use now?
function scheduleWanted() {
  if (document.hidden) return false;
  if (!app.started && pageOpen("featured")) return true;
  return Boolean(app.account?.signedIn) && (mySeat() != null || !app.started);
}

/// Gets the schedule and shows it.
export async function refreshFeatured() {
  if (options.forceOffline) {
    schedule = null;
    return render();
  }
  const r = await api("GET", "featured");
  if (r.ok) {
    schedule = r.data;
    skew = r.data.now_ms - Date.now();
  }
  render();
}

/// "15:00" in the player's own time.
export const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/// "4:05" or "1 h 12 min".
export function countdown(ms) {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s >= 3600) return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/// The race on now (its room open: the field is fixed), if it is this one.
const liveFor = (race) => (schedule?.live && schedule.live.race === race.id ? schedule.live : null);
/// Has it started? By the clock too: the schedule may be a minute old.
const begun = (race, live) => live.started || serverNow() >= race.starts_at_ms;

function render() {
  renderSeat();
  $("featured-msg").textContent = message;
  const signedIn = Boolean(app.account?.signedIn);
  $("featured-remind-box").hidden = !signedIn || !schedule;
  $("featured-email").hidden = !$("featured-remind").checked;
  if (!schedule) {
    $("featured-races").replaceChildren();
    $("featured-next").textContent = options.forceOffline ? "" : "Can't reach the server.";
    $("featured-all").hidden = true;
    return;
  }
  const races = schedule.races;
  const shown = all ? races : races.slice(0, SHOWN);
  $("featured-races").replaceChildren(...shown.map(raceRow));
  $("featured-all").hidden = races.length <= SHOWN;
  $("featured-all").textContent = all ? "Fewer" : `All ${races.length}`;
  tick();
}

/// The line above the list: the next start, counting down.
function tick() {
  if (!schedule) return;
  const next = schedule.races.find((r) => r.starts_at_ms > serverNow() || liveFor(r));
  const live = schedule.live;
  if (live?.racing) $("featured-next").textContent = "A race is on now: tap it to watch.";
  else if (next) $("featured-next").textContent = `Next race at ${clock(next.starts_at_ms)}, in ${countdown(next.starts_at_ms - serverNow())}.`;
  else $("featured-next").textContent = "";
}

/// When, how long, who is in; tapping it does what the right-hand side says.
function raceRow(race) {
  const live = liveFor(race);
  const mine = race.mine;
  const free = race.seats - race.people.length;
  let action = "";
  let go = null;
  if (live) {
    // Once started, the field is as it is: a seat nobody came for is a horse's.
    action = mine && !begun(race, live) ? "Ride" : "Watch";
    go = () => {
      getReady();
      openPage("room", `race=${live.code}`);
    };
  } else if (race.open && mine) {
    action = "Give up seat";
    go = () => seat("featured/give-up", race.id);
  } else if (race.open && free > 0) {
    action = "Take a seat";
    go = () => seat("featured/seat", race.id);
  } else if (race.open) {
    action = "Full";
  } else {
    action = mine ? "Your race" : "Seats closed";
  }
  const button = document.createElement("button");
  button.type = "button";
  button.className = "race-row";
  button.disabled = !go;
  const who = document.createElement("span");
  who.className = "board-who";
  const time = document.createElement("b");
  time.textContent = `${clock(race.starts_at_ms)} · ${race.laps * race.lap_km} km`;
  const people = document.createElement("small");
  const riders = race.people.map((p) => p ?? "a rider");
  people.textContent = `${race.laps} × ${race.lap_km} km · ${race.people.length}/${race.seats} seats taken${riders.length ? `: ${riders.join(", ")}` : ""}`;
  who.append(time, people);
  const what = document.createElement("span");
  what.className = "board-main";
  what.textContent = action;
  button.append(who, what);
  if (go) button.addEventListener("click", go);
  const li = document.createElement("li");
  li.classList.toggle("mine", mine);
  li.append(button);
  return li;
}

/// What "Agree and take the seat" does while the question is open.
let onAgree = null;

/// The seat question: signed out, it points to the Profile; without consent
/// (asked once: the server keeps it), it asks for it.
function askSeat(race) {
  const signedIn = Boolean(app.account?.signedIn);
  $("seat-ask-title").textContent = signedIn ? "Take a seat?" : "Sign in first";
  $("seat-ask-text").textContent = signedIn
    ? "Riders with a seat are shown on airace.fun, where people bet on the races, with their display name and " +
      "featured-race record (races, wins, places), and their betting record if they bet (profit, bets won). You can " +
      "take this back on your Profile."
    : "A seat in the featured race needs an account: sign in on your Profile.";
  $("seat-ask-yes").textContent = signedIn ? "Agree and take the seat" : "Go to Profile";
  onAgree = signedIn ? () => seat("featured/seat", race, true) : () => openPage("profile");
  $("seat-ask").hidden = false;
  $("seat-ask-yes").focus();
}

async function seat(path, race, agree = false) {
  if (path === "featured/seat" && (!app.account?.signedIn || (!schedule?.agreed && !agree))) return askSeat(race);
  const body = { race };
  if (path === "featured/seat") {
    if (agree) body.agree = true;
    if ($("featured-remind").checked) body.remind = $("featured-email").value;
  }
  message = path === "featured/seat" ? "Taking the seat…" : "Giving up the seat…";
  render();
  const r = await api("POST", path, body);
  if (r.ok && r.data.remind) message = "Seat taken: you'll get one email when its room opens.";
  else if (r.ok) message = path === "featured/seat" ? "Seat taken." : "Seat given up.";
  else message = ERRORS[r.data.error] ?? (r.status === 0 ? "Can't reach the server." : "Something went wrong.");
  await refreshFeatured();
}

/// Your seat on the home page: when, and once its room is open, a tap into
/// it.
function renderSeat() {
  const race = seatRace();
  $("featured-mine").hidden = !race;
  if (!race) return;
  const live = liveFor(race);
  $("featured-mine-when").textContent = `Your featured race: ${clock(race.starts_at_ms)}`;
  $("featured-mine-sub").textContent = live
    ? begun(race, live) ? "It has started: tap to watch" : "Its room is open: tap to ride"
    : `Its room opens at ${clock(race.starts_at_ms - 10 * 60_000)}, ${countdown(race.starts_at_ms - 10 * 60_000 - serverNow())} from now`;
}

function openSeat() {
  const race = seatRace();
  const live = race && liveFor(race);
  if (live) {
    getReady();
    openPage("room", `race=${live.code}`);
  } else openPage("featured");
}

/// Waiting on the home or Featured page with a seat: into the race's room by
/// itself once it is open. Only who is in the room at the start rides.
function callToRoom() {
  const race = seatRace();
  const live = race && liveFor(race);
  if (!live || begun(race, live) || app.started || called.has(race.id)) return;
  if (!pageOpen("home") && !pageOpen("featured")) return;
  called.add(race.id);
  openPage("room", `race=${live.code}`);
}

/// Riding the endless road with a seat: a banner 10 and 2 minutes before
/// the start (Esc goes back to the menu, where the seat opens its room).
function seatBanner() {
  const race = seatRace();
  if (!race || !app.started || app.race) return;
  const left = race.starts_at_ms - serverNow();
  for (const minutes of BANNERS_AT_MIN) {
    const key = `${race.id}:${minutes}`;
    if (left <= minutes * 60_000 && left > 0 && !shown.has(key)) {
      shown.add(key);
      showFlash(`Your featured race starts in ${Math.ceil(left / 60_000)} min: ✕ and tap it on the menu`, 6);
    }
  }
}

export function setupFeatured() {
  $("featured-all").addEventListener("click", () => {
    all = !all;
    render();
  });
  $("featured-remind").addEventListener("change", () => {
    if ($("featured-remind").checked && !$("featured-email").value) $("featured-email").value = app.account?.email ?? "";
    render();
  });
  $("featured-mine").addEventListener("click", openSeat);
  const closeAsk = () => ($("seat-ask").hidden = true);
  $("seat-ask-no").addEventListener("click", closeAsk);
  $("seat-ask-yes").addEventListener("click", () => {
    closeAsk();
    onAgree?.();
  });
  $("seat-ask").addEventListener("pointerdown", (e) => {
    if (e.target === $("seat-ask")) closeAsk(); // tap outside the box
  });
  setInterval(() => {
    if (document.hidden) return;
    if (pageOpen("featured") && !app.started) tick();
    if (!app.started) renderSeat();
    callToRoom();
    seatBanner();
  }, 1000);
  // Signed in: the seat stays known, for the home page and the banners. The
  // open Featured page stays true for guests too.
  setInterval(() => {
    if (scheduleWanted()) refreshFeatured();
  }, SEAT_POLL_MS);
  // Back on this tab: the room may have opened meanwhile.
  document.addEventListener("visibilitychange", () => {
    if (scheduleWanted()) refreshFeatured();
  });
}
