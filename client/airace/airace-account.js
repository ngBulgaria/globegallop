// Your account on airace.fun (M30 C): the same accounts as globegallop.fun, on the
// same server. Signed out: bring the sign-in over from globegallop.fun (its hand-off
// page asks there first, js/handoff.js), or sign in with an email code here. Signed
// in: who you are, whether you're shown on airace.fun (needed for a seat in the
// featured race), sign out. The session is an HttpOnly cookie, as on the game.
// Signing in or out tells the bets (bets.js): the wallet and your bets.

import { api } from "/js/account.js";
import { askOtherSite, siteName } from "/js/handoff.js";
import { betsAccount, betsDeleted } from "/airace/bets.js";
import { raceLink } from "/airace/pages.js";
import { personLink } from "/airace/records.js";

const $ = (id) => document.getElementById(id);

const ERRORS = {
  bad_email: "That doesn't look like an email address.",
  mail_failed: "Couldn't send the email. Try again in a while.",
  disabled: "Sign-in isn't available right now.",
  expired: "That code expired or was used up: send a new one.",
  signed_out: "You were signed out. Sign in again.",
};

function errorText(r) {
  if (r.status === 0) return "Can't reach the server.";
  const e = r.data.error;
  if (e === "too_soon") return `Too many tries: wait ${r.data.retry_after} s.`;
  if (e === "wrong_code") {
    const left = r.data.attempts_left;
    return left > 0 ? `Wrong code, ${left} ${left === 1 ? "try" : "tries"} left.` : ERRORS.expired;
  }
  return ERRORS[e] ?? "Something went wrong.";
}

let state = null;
let otherSite = null;
let email = "";

function message(text, good = false) {
  $("acct-msg").textContent = text;
  $("acct-msg").classList.toggle("good", good);
}

function render() {
  const signedIn = Boolean(state?.signed_in);
  $("account").hidden = !state || (!state.enabled && !signedIn);
  $("acct-none").hidden = !$("account").hidden;
  // Your name in the menu, and Race yourself with this sign-in (M32 A).
  $("menu-account").textContent = signedIn ? state.name || "Your account" : "Sign in";
  for (const a of document.querySelectorAll("[data-race-yourself]")) {
    // Only one site (nobody has to run the second): the game is right here.
    a.href = raceLink(state && !otherSite ? location.origin : otherSite, signedIn);
  }
  $("acct-out").hidden = signedIn;
  $("acct-in").hidden = !signedIn;
  $("acct-handoff").hidden = !otherSite;
  if (otherSite) $("acct-handoff").textContent = `Use my ${siteName(otherSite)} account`;
  if (signedIn) {
    $("acct-who").textContent = state.name
      ? `Signed in as “${state.name}”`
      : `Signed in. Pick your name on ${otherSite ? siteName(otherSite) : "the game's Profile page"}.`;
    $("acct-airace").checked = Boolean(state.shown_on_airace);
  }
  // Your page (M30 E2): only while you're shown on airace.fun.
  const page = signedIn && state.shown_on_airace && state.name;
  $("acct-page").hidden = !page;
  if (page) $("acct-page").href = personLink(state.name);
  if (state) betsAccount(signedIn);
}

async function load() {
  const r = await api("GET", "/auth/me");
  if (r.ok) {
    state = r.data;
    otherSite = r.data.other_site ?? null;
  }
  render();
}

async function sendCode() {
  const typed = $("acct-email").value.trim();
  if (!typed) return;
  $("acct-send").disabled = true;
  const r = await api("POST", "/auth/start", { email: typed });
  $("acct-send").disabled = false;
  if (!r.ok) return message(errorText(r));
  email = typed;
  $("acct-code-row").hidden = false;
  $("acct-code").value = "";
  $("acct-code").focus();
  message("Code sent: check your inbox.", true);
}

async function verify() {
  const code = $("acct-code").value.replace(/\D/g, "");
  if (code.length !== 6) return message("The code has 6 digits.");
  $("acct-verify").disabled = true;
  const r = await api("POST", "/auth/verify", { email, code });
  $("acct-verify").disabled = false;
  if (!r.ok) return message(errorText(r));
  state = { ...r.data, other_site: otherSite };
  $("acct-email").value = "";
  $("acct-code-row").hidden = true;
  message("");
  render();
}

async function logout() {
  const r = await api("POST", "/auth/logout");
  if (r.ok) state = r.data;
  message("");
  render();
}

async function setShown(agree) {
  if (
    !agree &&
    !confirm(
      "Take it back? Your name and your featured-race and betting records leave airace.fun, and a seat you hold in a featured race whose seats are still open is given up.",
    )
  ) {
    $("acct-airace").checked = true;
    return;
  }
  const r = await api("POST", "/featured/consent", { agree });
  if (!r.ok) {
    $("acct-airace").checked = !agree;
    return message(errorText(r));
  }
  state = { ...state, shown_on_airace: agree };
  message(agree ? "You're shown on airace.fun." : "You're no longer shown on airace.fun.", true);
  render();
}

/// Deletes the records for good (the switch only hides them).
async function deleteRecords() {
  if (
    !confirm(
      "Delete your airace.fun records for good? Your featured-race record and your finished bets are deleted and can't be brought back, your name leaves airace.fun, and a seat you hold in a featured race whose seats are still open is given up. Your account, coins and open bets stay.",
    )
  ) {
    return;
  }
  const r = await api("DELETE", "/featured/records");
  if (!r.ok) return message(errorText(r));
  state = { ...state, shown_on_airace: false };
  message("Your airace.fun records are deleted.", true);
  render();
  betsDeleted();
}

const onEnter = (el, fn) =>
  el.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      fn();
    }
  });

$("acct-handoff").addEventListener("click", () => askOtherSite(otherSite));
$("acct-send").addEventListener("click", sendCode);
$("acct-verify").addEventListener("click", verify);
$("acct-logout").addEventListener("click", logout);
$("acct-airace").addEventListener("change", () => setShown($("acct-airace").checked));
$("acct-airace-delete").addEventListener("click", deleteRecords);
onEnter($("acct-email"), sendCode);
onEnter($("acct-code"), verify);
load();
