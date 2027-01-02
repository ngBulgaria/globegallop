// Email sign-in in the lobby (signin.js): your display name is locked to you
// (see server/src/auth.rs). The game connection sends the session cookie by itself.

import { siteName } from "./handoff.js";
import { api, errorText, SignIn } from "./signin.js";
import { canSave } from "./storage.js";

const $ = (id) => document.getElementById(id);

export class Account extends SignIn {
  /// onChange(state) runs after signing in or out (state: { signed_in, name, settings });
  /// needConsent() runs when someone wants to sign in without having
  /// accepted cookies (the session is a cookie).
  constructor({ onChange, needConsent }) {
    super({ enabled: false, signed_in: false, name: null, settings: null });
    this.onChange = onChange;
    this.needConsent = needConsent;
    $("acct-open").addEventListener("click", () => this.showForm(true));
    $("acct-logout-all").addEventListener("click", () => this.logoutEverywhere());
    $("acct-delete").addEventListener("click", () => this.deleteAccount());
    $("acct-cancel").addEventListener("click", () => this.showForm(false));
  }

  /// Hides the panel if sign-in is off or the server is unreachable.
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

  fromOtherSite() {
    if (!canSave()) {
      this.handoffNext = true;
      this.needConsent();
      return;
    }
    super.fromOtherSite();
  }

  /// Cookies were accepted or refused, asked because of signing in: on with
  /// what was wanted (the other site's account, or the email form).
  consented(yes) {
    const handoff = yes && this.handoffNext;
    this.handoffNext = false;
    if (handoff) this.fromOtherSite();
    else this.showForm(yes);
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

  async logoutEverywhere() {
    if (!confirm("Sign out on all your devices, this one too?")) return;
    const r = await api("POST", "/auth/logout-everywhere");
    if (!r.ok) return this.message(errorText(r));
    this.update(r.data, "Signed out on all your devices.");
  }

  async deleteAccount() {
    if (!confirm("Delete your account? Your locked name and saved settings are removed.")) return;
    const r = await api("DELETE", "/account");
    if (!r.ok) return this.message(errorText(r));
    this.update(r.data, "Account deleted.");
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
