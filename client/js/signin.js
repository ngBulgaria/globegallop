// Signing in by email code, for both sites (M47 A): globegallop.fun's profile page
// (account.js) and airace.fun (airace-account.js) have the same fields (ids acct-...)
// and the same server (server/src/auth.rs); each draws its own state. The session is
// an HttpOnly cookie, so no page ever sees the token.

import { askOtherSite } from "./handoff.js";

const $ = (id) => document.getElementById(id);

/// JSON request; resolves to { ok, status, data } (status 0: no server).
/// `keepalive`: it goes through even if the page is being closed.
export async function api(method, path, body, keepalive = false) {
  try {
    const res = await fetch(path, {
      method,
      headers: body ? { "Content-Type": "application/json" } : {},
      body: body ? JSON.stringify(body) : undefined,
      cache: "no-store",
      keepalive,
      credentials: "same-origin",
    });
    let data = {};
    try {
      data = await res.json();
    } catch {}
    return { ok: res.ok, status: res.status, data };
  } catch {
    return { ok: false, status: 0, data: {} };
  }
}

const ERRORS = {
  bad_email: "That doesn't look like an email address.",
  mail_failed: "Couldn't send the email. Try again in a while.",
  disabled: "Sign-in isn't available right now.",
  expired: "That code expired or was used up: send a new one.",
  taken: "Someone else has locked that name.",
  bad_name: "That name breaks the name rules.",
  signed_out: "You were signed out. Sign in again.",
  server: "Something went wrong on our side. Try again.",
};

export function errorText(r) {
  if (r.status === 0) return "Can't reach the server.";
  const e = r.data.error;
  if (e === "too_soon") return `Too many tries: wait ${r.data.retry_after} s.`;
  if (e === "wrong_code") {
    const left = r.data.attempts_left;
    return left > 0 ? `Wrong code, ${left} ${left === 1 ? "try" : "tries"} left.` : ERRORS.expired;
  }
  return ERRORS[e] ?? "Something went wrong.";
}

export class SignIn {
  /// `state`: what /auth/me says ({ enabled, signed_in, name, ... }), until
  /// then this one. Whoever extends this draws it in render().
  constructor(state) {
    this.state = state;
    this.email = "";
    this.otherSite = null; // the other site's address (M30 C: one account on both)
    $("acct-handoff").addEventListener("click", () => this.fromOtherSite());
    $("acct-airace").addEventListener("change", () => this.setShown($("acct-airace").checked));
    $("acct-send").addEventListener("click", () => this.sendCode());
    $("acct-verify").addEventListener("click", () => this.verify());
    $("acct-logout").addEventListener("click", () => this.logout());
    $("acct-airace-delete").addEventListener("click", () => this.deleteRecords());
    const onEnter = (el, fn) =>
      el.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          fn();
        }
      });
    onEnter($("acct-email"), () => this.sendCode());
    onEnter($("acct-code"), () => this.verify());
  }

  get signedIn() {
    return Boolean(this.state?.signed_in);
  }

  /// After signing in or out, or a change to the account.
  onChange() {}

  /// Asks the server who we are (the state stays as it was if it is unreachable).
  async load() {
    const r = await api("GET", "/auth/me");
    if (r.ok) {
      this.state = r.data;
      this.otherSite = r.data.other_site ?? null;
    }
    this.render();
    return this.state;
  }

  /// The new state, and what to say about it.
  update(state, text = "") {
    this.state = state;
    this.message(text, true);
    this.render();
    this.onChange(state);
  }

  message(text, good = false) {
    const el = $("acct-msg");
    el.textContent = text;
    el.classList.toggle("good", good);
  }

  /// Brings the sign-in over from the other site (it asks there first).
  fromOtherSite() {
    askOtherSite(this.otherSite);
  }

  async sendCode() {
    const email = $("acct-email").value.trim();
    if (!email) return;
    $("acct-send").disabled = true;
    const r = await api("POST", "/auth/start", { email });
    $("acct-send").disabled = false;
    if (!r.ok) return this.message(errorText(r));
    this.email = email;
    $("acct-code-row").hidden = false;
    $("acct-code").value = "";
    $("acct-code").focus();
    this.message("Code sent: check your inbox.", true);
  }

  async verify() {
    const code = $("acct-code").value.replace(/\D/g, "");
    if (code.length !== 6) return this.message("The code has 6 digits.");
    $("acct-verify").disabled = true;
    const r = await api("POST", "/auth/verify", { email: this.email, code });
    $("acct-verify").disabled = false;
    if (!r.ok) return this.message(errorText(r));
    $("acct-email").value = "";
    $("acct-code-row").hidden = true;
    this.update(r.data);
  }

  async logout() {
    const r = await api("POST", "/auth/logout");
    this.update(r.ok ? r.data : this.state);
  }

  /// Shown on airace.fun or no longer; taking it back gives up a seat in a
  /// featured race whose seats are still open.
  async setShown(agree) {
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
      return this.message(errorText(r));
    }
    const text = agree ? "You're shown on airace.fun." : "You're no longer shown on airace.fun.";
    this.update({ ...this.state, shown_on_airace: agree }, text);
  }

  /// Deletes the airace.fun records for good (the switch only hides them).
  /// Resolves to whether they are gone.
  async deleteRecords() {
    if (
      !confirm(
        "Delete your airace.fun records for good? Your featured-race record and your finished bets are deleted and can't be brought back, your name leaves airace.fun, and a seat you hold in a featured race whose seats are still open is given up. Your account, coins and open bets stay.",
      )
    ) {
      return false;
    }
    const r = await api("DELETE", "/featured/records");
    if (!r.ok) {
      this.message(errorText(r));
      return false;
    }
    this.update({ ...this.state, shown_on_airace: false }, "Your airace.fun records are deleted.");
    return true;
  }
}
