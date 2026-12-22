// One account on both sites (M30 C): bringing the sign-in over from the other site
// (globegallop.fun and airace.fun). This tab goes to the other site's hand-off page
// (client/handoff/), which asks there "Sign in on <this site> as X?" and sends the tab
// back with a one-time token. The state proves that this tab asked: a link from
// somebody else never signs you in to their account. It is kept in sessionStorage,
// for this alone, and gone when the tab closes.

export const HANDOFF_STATE = "gallop.handoff";

/// Goes to `otherSite`'s hand-off page (an origin, from /auth/me); comes back to this page.
export function askOtherSite(otherSite) {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  const state = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  try {
    sessionStorage.setItem(HANDOFF_STATE, state);
  } catch {}
  const back = location.pathname + location.hash;
  location.href = `${otherSite}/handoff/?state=${state}&back=${encodeURIComponent(back)}`;
}

/// `back` if it is a path on this site, else "/" (never another site).
export function safeBack(back) {
  // Printable ASCII only: browsers drop tabs and line breaks from an address, so
  // "/<tab>/evil.example" would be another site.
  return typeof back === "string" && /^\/(?![/\\])[!-~]*$/.test(back) ? back : "/";
}

/// The host name of an origin, for people to read ("airace.fun").
export function siteName(origin) {
  try {
    return new URL(origin).hostname;
  } catch {
    return "the other site";
  }
}
