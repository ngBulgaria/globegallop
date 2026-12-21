// The hand-off page (M30 C: one account on both sites), on either site. Two jobs:
// - Asked by the other site (?state=…&back=…): signed in here, it asks "Sign in on
//   <other site> as X?"; yes gets a one-time link from the server (POST
//   /auth/handoff/start) and goes there; no goes back.
// - Arrived with that link (#token=…&state=…&back=…): if this tab asked (the state it
//   kept, js/handoff.js), it trades the token for a session here (POST /auth/handoff)
//   and goes back to the page it started from.

import { api } from "/js/account.js";
import { HANDOFF_STATE, safeBack, siteName } from "/js/handoff.js";

const $ = (id) => document.getElementById(id);
const text = (t) => ($("text").textContent = t);

/// Shows `message` with one button back to `href`.
function only(message, href, label) {
  text(message);
  $("yes").hidden = true;
  $("no").href = href;
  $("no").textContent = label;
  $("buttons").hidden = false;
}

async function arrived(fragment) {
  // The token out of the address bar and the history at once.
  history.replaceState(null, "", location.pathname);
  const back = safeBack(fragment.get("back"));
  let asked = null;
  try {
    asked = sessionStorage.getItem(HANDOFF_STATE);
    sessionStorage.removeItem(HANDOFF_STATE);
  } catch {}
  if (!asked || asked !== fragment.get("state")) {
    only("This sign-in wasn't asked for in this tab, so it wasn't used.", back, "Back");
    return;
  }
  text("Signing you in…");
  const r = await api("POST", "/auth/handoff", { token: fragment.get("token") ?? "" });
  if (r.ok) {
    location.replace(back);
    return;
  }
  const why = r.status === 0 ? "Can't reach the server." : "That sign-in has expired or was used. Try again.";
  only(why, back, "Back");
}

async function asked(params) {
  const state = params.get("state") ?? "";
  const back = safeBack(params.get("back"));
  const r = await api("GET", "/auth/me");
  if (!r.ok || !r.data.other_site) {
    text("Can't reach the server. Try again in a while.");
    return;
  }
  const other = r.data.other_site;
  const there = siteName(other);
  const here = location.hostname;
  if (!r.data.signed_in) {
    only(
      `You aren't signed in on ${here}. Sign in on ${there} with your email instead: it's the same account.`,
      other + back,
      `Back to ${there}`,
    );
    return;
  }
  text(r.data.name ? `Sign in on ${there} as “${r.data.name}”?` : `Sign in on ${there} with your account from ${here}?`);
  $("no").href = other + back;
  $("buttons").hidden = false;
  $("yes").addEventListener("click", async () => {
    $("yes").disabled = true;
    const s = await api("POST", "/auth/handoff/start");
    if (!s.ok) {
      $("yes").disabled = false;
      text(s.data.error === "too_soon" ? "Too many tries: wait a while." : "That didn't work. Try again.");
      return;
    }
    location.href = `${s.data.url}&state=${encodeURIComponent(state)}&back=${encodeURIComponent(back)}`;
  });
}

const fragment = new URLSearchParams(location.hash.slice(1));
if (fragment.has("token")) arrived(fragment);
else asked(new URLSearchParams(location.search));
