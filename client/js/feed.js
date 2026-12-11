// The kill feed (top right): who unseated whom, shields, falls. A few lines,
// each fading after some seconds.

import { $ } from "./app.js";

const FEED_LINES = 4; // lines kept
const FEED_SECONDS = 6; // how long each stays

const feed = $("feed");

/// Adds a line from text and name spans (hud.js riderName).
export function feedLine(...parts) {
  const line = document.createElement("div");
  line.born = performance.now();
  for (const part of parts) line.append(part);
  feed.append(line);
  while (feed.children.length > FEED_LINES) feed.firstChild.remove();
}

/// Every frame: lines older than FEED_SECONDS go.
export function fadeFeed(now) {
  for (const line of [...feed.children]) {
    if (now - line.born > FEED_SECONDS * 1000) line.remove();
  }
}
