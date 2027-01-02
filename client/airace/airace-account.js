// Your account on airace.fun (M30 C): the same accounts as globegallop.fun, on the
// same server. Signed out: bring the sign-in over from globegallop.fun (its hand-off
// page asks there first, js/handoff.js), or sign in with an email code here. Signed
// in: who you are, whether you're shown on airace.fun (needed for a seat in the
// featured race), sign out (js/signin.js, as on the game's profile page).
// Signing in or out tells the bets (bets.js): the wallet and your bets.

import { siteName } from "/js/handoff.js";
import { SignIn } from "/js/signin.js";
import { betsAccount, betsDeleted } from "/airace/bets.js";
import { raceLink } from "/airace/pages.js";
import { personLink } from "/airace/records.js";

const $ = (id) => document.getElementById(id);

class AiraceAccount extends SignIn {
  render() {
    const { state, otherSite, signedIn } = this;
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

  async deleteRecords() {
    if (await super.deleteRecords()) betsDeleted();
  }
}

new AiraceAccount(null).load();
