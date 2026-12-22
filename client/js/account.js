// Email sign-in in the lobby: send a code, type it in, and your display name
// is locked to you (see server/src/auth.rs). The session is an HttpOnly
// cookie, so this page never sees the token; the game connection sends the
// cookie by itself.

import { askOtherSite, siteName } from "./handoff.js";
import { canSave } from "./storage.js";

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

export class Account {
  /// onChange(state) runs after signing in or out (state: { signed_in, name, settings });
  /// needConsent() runs when someone wants to sign in without having
  /// accepted cookies (the session is a cookie).
  constructor({ onChange, needConsent }) {
    this.onChange = onChange;
    this.needConsent = needConsent;
    this.state = { enabled: false, signed_in: false, name: null, settings: null };
    this.email = "";
    this.otherSite = null; // the other site's address (M30 C: one account on both)
    $("acct-open").addEventListener("click", () => this.showForm(true));
    $("acct-handoff").addEventListener("click", () => this.fromOtherSite());
    $("acct-airace").addEventListener("change", () => this.setShown($("acct-airace").checked));
    $("acct-send").addEventListener("click", () => this.sendCode());
    $("acct-verify").addEventListener("click", () => this.verify());
    $("acct-logout").addEventListener("click", () => this.logout());
    $("acct-logout-all").addEventListener("click", () => this.logoutEverywhere());
    $("acct-airace-delete").addEventListener("click", () => this.deleteRecords());
    $("acct-delete").addEventListener("click", () => this.deleteAccount());
    $("acct-cancel").addEventListener("click", () => this.showForm(false));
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
    return this.state.signed_in;
  }

  /// Asks the server who we are; hides the panel if sign-in is off or the
  /// server is unreachable.
  async load() {
    const r = await api("GET", "/auth/me");
    if (r.ok) this.state = r.data;
    if (r.ok) this.otherSite = r.data.other_site ?? null;
    this.render();
    return this.state;
  }

  render() {
    const { enabled, signed_in, name } = this.state;
    $("account").hidden = !enabled && !signed_in;
    $("acct-guest").hidden = signed_in || !$("acct-form").hidden;
    $("acct-signed").hidden = !signed_in;
    if (signed_in) {
      $("acct-form").hidden = true;
      $("acct-status").textContent = name ? `Signed in · “${name}” is yours` : "Signed in · pick a name to lock it";
    }
    $("acct-handoff").hidden = signed_in || !this.otherSite;
    if (this.otherSite) $("acct-handoff").textContent = `Signed in on ${siteName(this.otherSite)}? Use that account`;
    $("acct-airace-row").hidden = !signed_in;
    $("acct-airace-delete").hidden = !signed_in;
    $("acct-airace").checked = Boolean(this.state.shown_on_airace);
  }

  /// Brings the sign-in over from the other site (it asks there first).
  fromOtherSite() {
    if (!canSave()) {
      this.handoffNext = true;
      this.needConsent();
      return;
    }
    askOtherSite(this.otherSite);
  }

  /// Cookies were accepted or refused, asked because of signing in: on with
  /// what was wanted (the other site's account, or the email form).
  consented(yes) {
    const handoff = yes && this.handoffNext;
    this.handoffNext = false;
    if (handoff) this.fromOtherSite();
    else this.showForm(yes);
  }

  /// Shown on airace.fun or no longer; taking it back gives up a seat in an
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
    this.state = { ...this.state, shown_on_airace: agree };
    this.message(agree ? "You're shown on airace.fun." : "You're no longer shown on airace.fun.", true);
    this.render();
    this.onChange(this.state);
  }

  /// Deletes the airace.fun records for good (the switch only hides them).
  async deleteRecords() {
    if (
      !confirm(
        "Delete your airace.fun records for good? Your featured-race record and your finished bets are deleted and can't be brought back, your name leaves airace.fun, and a seat you hold in a featured race whose seats are still open is given up. Your account, coins and open bets stay.",
      )
    ) {
      return;
    }
    const r = await api("DELETE", "/featured/records");
    if (!r.ok) return this.message(errorText(r));
    this.state = { ...this.state, shown_on_airace: false };
    this.message("Your airace.fun records are deleted.", true);
    this.render();
    this.onChange(this.state);
  }

  showForm(open) {
    if (open && !canSave()) {
      this.needConsent();
      return;
    }
    $("acct-form").hidden = !open;
    $("acct-code-row").hidden = true;
    this.message("");
    this.render();
    if (open) $("acct-email").focus();
  }

  message(text, good = false) {
    const el = $("acct-msg");
    el.textContent = text;
    el.classList.toggle("good", good);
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
    this.state = r.data;
    $("acct-email").value = "";
    this.message("");
    this.render();
    this.onChange(this.state);
  }

  async logout() {
    const r = await api("POST", "/auth/logout");
    if (r.ok) this.state = r.data;
    this.message("");
    this.render();
    this.onChange(this.state);
  }

  async logoutEverywhere() {
    if (!confirm("Sign out on all your devices, this one too?")) return;
    const r = await api("POST", "/auth/logout-everywhere");
    if (!r.ok) return this.message(errorText(r));
    this.state = r.data;
    this.message("Signed out on all your devices.", true);
    this.render();
    this.onChange(this.state);
  }

  async deleteAccount() {
    if (!confirm("Delete your account? Your locked name and saved settings are removed.")) return;
    const r = await api("DELETE", "/account");
    if (!r.ok) return this.message(errorText(r));
    this.state = r.data;
    this.message("Account deleted.", true);
    this.render();
    this.onChange(this.state);
  }

  /// Locks `name` to the signed-in account. Resolves to null on success,
  /// else the reason to show.
  async claimName(name) {
    const r = await api("POST", "/account/name", { name });
    if (!r.ok) return errorText(r);
    this.state = { ...this.state, name: r.data.name };
    this.render();
    return null;
  }

  /// Saves settings to the signed-in account (best effort; settings.js sends
  /// one at a time, the last perhaps as the page closes).
  async saveSettings(settings) {
    const r = await api("PUT", "/account/settings", { settings }, true);
    if (r.ok) this.state = { ...this.state, settings };
  }

  /// Whether someone else has locked `name` (false if we can't tell).
  async nameLocked(name) {
    const r = await api("GET", `/names/check?name=${encodeURIComponent(name)}`);
    return r.ok && r.data.locked === true;
  }
}
