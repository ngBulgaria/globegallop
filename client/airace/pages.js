// airace.fun's pages and menu (M32 A): one page at a time, each with its own
// address (#bet), so links and the browser's back button work. A horse's and
// a person's page (#horse=3, #person=Name) are filled in by records.js.
// A past race (#replay=12, #highlights=12) is watched on the Watch page.
// What a page shows comes from the other scripts, whichever page is open.

/// The pages by address; the first is the front page. All have a menu button
/// but Watch, which the front page leads to.
export const PAGES = {
  next: "airace.fun",
  watch: "Watch",
  bet: "Bet",
  past: "Past races",
  mybets: "My bets",
  horses: "Horses",
  account: "Your account",
};
/// The menu button a record page belongs under.
const RECORD_UNDER = { horse: "horses", person: "horses" };
/// A past race by its number, on the Watch page.
const REPLAYS = { replay: "Full race", highlights: "Highlights" };

/// What an address asks for: { page, menu (the button lit), kind and value
/// of a record page or a past race }. Anything unknown is the front page.
export function pageOf(hash) {
  const [kind, raw] = hash.replace(/^#/, "").split(/=(.*)/s);
  if (Object.hasOwn(RECORD_UNDER, kind) && raw) {
    let value = raw;
    try {
      value = decodeURIComponent(raw);
    } catch {} // a broken link: nobody by that name
    return { page: "record", menu: RECORD_UNDER[kind], kind, value };
  }
  if (Object.hasOwn(REPLAYS, kind) && /^\d+$/.test(raw)) return { page: "watch", menu: "past", kind, value: raw };
  const page = Object.hasOwn(PAGES, kind) ? kind : "next";
  return { page, menu: page === "watch" ? "next" : page };
}

/// Where "Race yourself" goes: the featured race's page in Globe Gallop on
/// `game` (its origin). Signed in here, the game offers to bring that
/// sign-in over (client/js/lobby.js) unless it has one.
export function raceLink(game, signedIn) {
  return `${game || "https://globegallop.fun"}/#featured${signedIn ? "=airace" : ""}`;
}

/// Shows the page the address asks for, now and whenever it changes.
export function setupPages() {
  const front = document.title;
  let moved = false; // did we get here from another page of ours?
  const show = () => {
    const { page, menu, kind, value } = pageOf(location.hash);
    for (const el of document.querySelectorAll("main > [data-page]")) el.hidden = el.dataset.page !== page;
    for (const a of document.querySelectorAll("[data-menu]")) {
      if (a.dataset.menu === menu) a.setAttribute("aria-current", "page");
      else a.removeAttribute("aria-current");
    }
    document.title = page === "next" ? front : `${REPLAYS[kind] ?? value ?? PAGES[page]} · airace.fun`;
    scrollTo(0, 0);
  };
  addEventListener("hashchange", () => {
    moved = true;
    show();
  });
  // Back from a record: to where it was opened, if that was here.
  for (const a of document.querySelectorAll(".back")) {
    a.addEventListener("click", (e) => {
      if (!moved) return;
      e.preventDefault();
      history.back();
    });
  }
  show();
}

/// ‹ Newer · Page 2 of 14 · Older › in `el` for a list the server sends in
/// pages (`data`: { page, pages }); `go(page)` opens one. One page: nothing.
export function pager(el, { page, pages }, go) {
  el.hidden = pages <= 1;
  const button = (text, to) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = text;
    b.disabled = to < 1 || to > pages;
    b.addEventListener("click", () => go(to));
    return b;
  };
  const at = document.createElement("span");
  at.textContent = `Page ${page} of ${pages}`;
  el.replaceChildren(button("‹ Newer", page - 1), at, button("Older ›", page + 1));
}

let formOpen = null; // whose form a tap opened (`key` of formButton), one at a time

/// The line `text` under a horse's or person's name (their name above it, with
/// `name`) and their form `form` (the last places), which shows while the mouse
/// is over the row, or once this is tapped until the next tap (M35 B,
/// airace.css .runner). `key` tells it from every other on the pages.
export function formButton(key, text, form, name) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "runner";
  b.dataset.form = key;
  b.setAttribute("aria-expanded", String(formOpen === key));
  if (name) {
    const bold = document.createElement("b");
    bold.textContent = name;
    b.append(bold);
  }
  const line = document.createElement("small");
  line.textContent = text;
  const places = document.createElement("span");
  places.className = "form";
  places.textContent = form;
  line.append(places);
  b.append(line);
  b.addEventListener("click", () => {
    formOpen = formOpen === key ? null : key;
    for (const other of document.querySelectorAll(".runner")) {
      other.setAttribute("aria-expanded", String(other.dataset.form === formOpen));
    }
  });
  return b;
}
