// Joining the endless road while the server is swapped for a newer one: the
// old one answers that it is updating, then for a moment there is none (the
// proxy in front answers for it), then the next one is there. Pure, so Node
// can test it (tests/client/).

export const RETRY_MS = 1000;
/// How long to keep trying: once the server said it is updating, and when we
/// only find that it is away.
export const UPDATING_MS = 60_000;
export const AWAY_MS = 15_000;

/// The answer of `connect()` (connection.js: null, unreachable), asked again
/// every second while the server is being swapped. `away()`: is there no
/// server, but something answering for it? `waiting()` runs once if we wait.
export async function joinThroughUpdate({ connect, away, waiting, sleep, now }) {
  let joined = await connect();
  const told = joined?.updating;
  if (!told && (joined || !(await away()))) return joined;
  waiting();
  const until = now() + (told ? UPDATING_MS : AWAY_MS);
  while ((!joined || joined.updating) && now() < until) {
    await sleep(RETRY_MS);
    joined = await connect();
  }
  return joined;
}
