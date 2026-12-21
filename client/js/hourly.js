// The hourly race (M30 A) on the Race page: the races to come, one at the top
// of every hour, a seat in one (signed in; one at a time, until 10 minutes
// before its start), and the race on now to watch, or to ride with a seat.
// The server keeps the schedule (server/src/featured.rs, GET /featured); the
// race itself is a room like the others (room.js), which the server runs.

import { api } from "./account.js";
import { app, $, options } from "./app.js";
import { getReady } from "./lobby.js";
import { openPage, pageOpen } from "./menu.js";

const SHOWN = 6; // races listed until "All 24"
const ERRORS = {
  seats_closed: "The seats for that race are closed.",
  seats_full: "That race is full.",
  have_seat: "You have a seat in another race: give it up first.",
  no_seat: "You have no seat in that race.",
  signed_out: "Sign in on your Profile to take a seat.",
};

/// As last fetched: { now_ms, races, results, seat, live }, and the clock's
/// difference to ours.
let schedule = null;
let skew = 0;
let all = false;
let message = "";

/// The race we have a seat in (its id), if any.
export const mySeat = () => schedule?.seat ?? null;

/// Now, by the server's clock (ms).
export const serverNow = () => Date.now() + skew;

/// Gets the schedule and shows it.
export async function refreshHourly() {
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

function render() {
  $("hourly-msg").textContent = message;
  if (!schedule) {
    $("hourly").replaceChildren();
    $("hourly-next").textContent = options.forceOffline ? "" : "Can't reach the server.";
    $("hourly-all").hidden = true;
    return;
  }
  const races = schedule.races;
  const shown = all ? races : races.slice(0, SHOWN);
  $("hourly").replaceChildren(...shown.map(raceRow));
  $("hourly-all").hidden = races.length <= SHOWN;
  $("hourly-all").textContent = all ? "Fewer" : `All ${races.length}`;
  tick();
}

/// The line above the list: the next start, counting down.
function tick() {
  if (!schedule) return;
  const next = schedule.races.find((r) => r.starts_at_ms > serverNow() || liveFor(r));
  const live = schedule.live;
  if (live?.racing) $("hourly-next").textContent = "A race is on now: tap it to watch.";
  else if (next) $("hourly-next").textContent = `Next race at ${clock(next.starts_at_ms)}, in ${countdown(next.starts_at_ms - serverNow())}.`;
  else $("hourly-next").textContent = "";
}

/// When, how long, who is in; tapping it does what the right-hand side says.
function raceRow(race) {
  const live = liveFor(race);
  const mine = race.mine;
  const free = race.seats - race.people.length;
  let action = "";
  let go = null;
  if (live) {
    action = mine ? "Ride" : "Watch";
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

async function seat(path, race) {
  if (!app.account?.signedIn) {
    message = ERRORS.signed_out;
    return render();
  }
  const r = await api("POST", path, { race });
  message = r.ok ? "" : ERRORS[r.data.error] ?? (r.status === 0 ? "Can't reach the server." : "Something went wrong.");
  await refreshHourly();
}

export function setupHourly() {
  $("hourly-all").addEventListener("click", () => {
    all = !all;
    render();
  });
  setInterval(() => {
    if (pageOpen("race") && !app.started && !document.hidden) tick();
  }, 1000);
}
