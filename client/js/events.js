// Effects for what happens in the game: one small handler per event kind
// from Game.take_events() (plain objects, see wasm.rs), and the kick, jump
// and landing sounds seen in the rider state (they have no events).

import { app } from "./app.js";
import { SPELLS } from "./input.js";
import { showFlash, riderName, noteUnseat } from "./hud.js";
import { feedLine } from "./feed.js";
import { buzz } from "./controls.js";

// Hit effects when you are involved.
const HIT_STOP_MS = 70;
const VIBRATE_MS = 40;
// Thrown off by a rock, a tree, a boulder, a herd, the road edge or the river (M13 C).
const THROWN_VIBRATE_MS = 80;

const launchedAt = new Map(); // rider id -> time of their last cliff launch

/// Whether an event gets words (a feed line, rising text): only when it is
/// about you, the rider you follow or another player. What bots do among
/// themselves shows as dust, rings and sounds only, or the screen fills up.
function worthWords(e) {
  return [e.rider, e.by, e.victim].some((id) => id != null && (id === app.game.player_id || !app.game.rider_is_bot(id)));
}

/// Plays every event's effects. `riders` as parsed this frame, player
/// first. Watching, nobody is "me": the rider followed is like the rest.
export function handleEvents(events, riders) {
  const byId = new Map(riders.map((r) => [r.id, r]));
  const me = riders[0];
  const c = {
    myId: app.watchMode ? -1 : app.game.player_id,
    rider: (id) => byId.get(id),
    /// A sound at a rider's place; none for a rider not drawn (yet): we
    /// don't know where it would come from.
    at: (name, id) => byId.has(id) && app.sound.play(name, byId.get(id), me),
  };
  for (const e of events) {
    const words = worthWords(e);
    c.feed = (...parts) => words && feedLine(...parts);
    c.popup = (...args) => words && app.renderer.popup(...args);
    HANDLERS[e.type]?.(e, c, app.renderer);
  }
}

/// Shakes the camera and buzzes: you were thrown.
function thrown() {
  app.renderer.cameras.shakeCamera();
  buzz(THROWN_VIBRATE_MS);
}

/// Handlers by event type: (event, context, renderer). Words go through
/// c.feed and c.popup, which keep quiet about bots among themselves.
const HANDLERS = {
  Unseat(e, c, renderer) {
    const victim = c.rider(e.victim);
    const gain = e.points + e.bounty;
    const points = app.race ? "" : ` +${gain}`; // a race is won by place
    const mine = e.by === c.myId;
    const meHit = e.victim === c.myId;
    renderer.puff(victim, true, mine || meHit ? 2.4 : 1.6);
    c.at("unseat", e.victim);
    if (mine) {
      noteUnseat(e.victim);
      app.sound.play(e.bounty > 0 ? "fanfare" : "score");
    }
    renderer.flash(victim);
    if (points) c.popup(victim, `+${gain}`, mine);
    if (mine || meHit) {
      renderer.hitStop(HIT_STOP_MS);
      buzz(VIBRATE_MS);
    }
    if (meHit) renderer.cameras.shakeCamera();
    if (mine) showFlash((points && e.bounty > 0 ? "Bounty!" : "Got one!") + points, 1.2);
    if (mine && e.how === "kick") {
      app.tips.did("kick");
      app.sound.play("boost"); // knocking someone off with a kick boosts you
    }
    if (e.how === "lasso") c.at("snap", e.victim);
    const verb = { landing: " landed on ", lasso: " lassoed ", kick: " kicked " }[e.how];
    const bounty = e.bounty > 0 ? ` · bounty ${e.bounty}` : "";
    c.feed(riderName(e.by), verb, riderName(e.victim), points && ` +${e.points}${bounty}`);
  },

  FellOffRoad(e, c, renderer) {
    renderer.puff(c.rider(e.rider));
    c.at("fall", e.rider);
    if (e.rider === c.myId) {
      thrown();
      showFlash("Too fast off the road!");
    }
    c.feed(riderName(e.rider), " rode off the road");
  },

  Trampled(e, c, renderer) {
    renderer.puff(c.rider(e.rider), false);
    c.at("trampled", e.rider);
    if (e.rider === c.myId) renderer.cameras.shakeCamera();
  },

  SpellPicked(e, c, renderer) {
    const r = c.rider(e.rider);
    renderer.flash(r);
    c.at("orb", e.rider);
    if (e.rider === c.myId) {
      c.popup(r, `${SPELLS[e.spell].icon} ${SPELLS[e.spell].label}`, true);
      app.input.spellPicked();
    }
  },

  SpellCast(e, c, renderer) {
    c.popup(c.rider(e.rider), SPELLS[e.spell].icon, e.rider === c.myId);
    c.at(e.spell, e.rider);
    if (e.rider === c.myId) {
      showFlash(SPELLS[e.spell].cast, 1.0);
      app.tips.did("magic");
    }
  },

  LassoMissed(e, c, renderer) {
    c.at("swish", e.rider);
    c.popup(c.rider(e.rider), "MISSED", e.by === c.myId);
    if (e.rider === c.myId) showFlash("A lasso just missed you!", 1.0);
    if (e.by === c.myId) showFlash("Missed!", 1.0);
  },

  ShieldBlocked(e, c, renderer) {
    renderer.flash(c.rider(e.rider));
    c.at("block", e.rider);
    c.feed(riderName(e.rider), "'s shield stopped ", riderName(e.by));
    if (e.rider === c.myId) showFlash("Shield held!", 1.0);
  },

  ShieldBroken(e, c, renderer) {
    renderer.flash(c.rider(e.rider));
    c.at("shatter", e.rider);
    c.feed("⚡ ", riderName(e.by), " broke ", riderName(e.rider), "'s shield");
  },

  Stumbled(e, c, renderer) {
    renderer.puff(c.rider(e.rider), false);
    c.at("stumble", e.rider);
    c.feed(riderName(e.rider), " stumbled on ", riderName(e.by), "'s vine");
    if (e.rider === c.myId) {
      renderer.cameras.shakeCamera();
      showFlash("Tangled in a vine!", 1.0);
    }
  },

  HitRock(e, c, renderer) {
    renderer.puff(c.rider(e.rider), e.thrown);
    c.at("rock", e.rider);
    if (e.thrown) {
      c.at("fall", e.rider);
      c.feed(riderName(e.rider), " hit a rock");
    }
    if (e.rider === c.myId) {
      if (e.thrown) thrown();
      showFlash(e.thrown ? "Hit a rock!" : "Stumbled on a rock", 1.2);
    }
  },

  Slipped(e, c, renderer) {
    renderer.puff(c.rider(e.rider), false);
    c.at("stumble", e.rider);
    if (e.rider === c.myId) {
      c.feed(riderName(e.rider), " slipped in the mud");
      showFlash("Slipped in the mud!", 1.0);
    }
  },

  Slingshot(e, c, renderer) {
    if (e.rider === c.myId) {
      app.tips.did("slipstream");
      c.popup(c.rider(e.rider), "SLINGSHOT!", true);
      renderer.cameras.slingshotKick();
      app.sound.play("slingshot");
    } else {
      c.at("slingshot", e.rider);
    }
  },

  SpeedPad(e, c, renderer) {
    c.at("pad", e.rider);
    if (e.rider === c.myId) {
      c.popup(c.rider(e.rider), "BOOST!", true);
      app.sound.play("boost");
      app.tips.did("boost");
    }
  },

  Launched(e, c, renderer) {
    renderer.puff(c.rider(e.rider), false);
    launchedAt.set(e.rider, performance.now());
    c.at("launch", e.rider);
  },

  CliffLanding(e, c, renderer) {
    const r = c.rider(e.rider);
    const mine = e.rider === c.myId;
    if (mine) app.tips.did("cliff");
    renderer.puff(r, true, e.good ? 2.0 : 1.6);
    c.at(e.good ? "landing" : "stumble", e.rider);
    if (!mine) return;
    if (e.good) {
      app.sound.play("boost");
      c.popup(r, "BOOST!", true);
      c.feed(riderName(e.rider), " — big landing!");
    }
    showFlash(e.good ? "Big landing!" : "Rough landing!", 1.2);
  },

  HazardHit(e, c, renderer) {
    const tree = e.hazard === "tree";
    const herd = e.hazard === "stampede";
    renderer.puff(c.rider(e.rider), e.thrown);
    c.at(e.thrown ? "fall" : "stumble", e.rider);
    if (e.thrown) {
      const how = herd ? " was trampled by cattle" : tree ? " was felled by a tree" : " was caught in a rockfall";
      c.feed(riderName(e.rider), how);
    }
    if (e.rider === c.myId) {
      if (e.thrown) thrown();
      const stumbled = tree ? "Stumbled over the trunk" : "Stumbled on a boulder";
      showFlash(e.thrown ? (herd ? "Trampled!" : tree ? "Timber!" : "Rockfall!") : stumbled, 1.2);
    }
  },

  FellInGap(e, c) {
    c.at("splash", e.rider);
    c.feed(riderName(e.rider), " fell through the broken bridge");
    if (e.rider === c.myId) {
      thrown();
      showFlash("Into the river!", 1.4);
    }
  },

  Remounted(e, c) {
    if (e.rider === c.myId) showFlash("Back in the saddle!", 1.0);
  },

  Respawned(e, c) {
    if (e.rider === c.myId) {
      showFlash("New horse!", 1.2);
      app.sound.play("respawn");
    }
  },
};

/// Kicks and jumps have no events: they are seen in the rider state.
const lastSeen = new Map(); // rider id -> { kicking, height }
export function actionSounds(riders, now) {
  const me = riders[0];
  const sound = app.sound;
  for (const r of riders) {
    const before = lastSeen.get(r.id);
    if (before) {
      if (r.kicking && !before.kicking) sound.play("kick", r, me);
      const launched = now - (launchedAt.get(r.id) ?? -1e9) < 1500;
      if (r.mounted && r.height > 0 && before.height === 0 && !launched) sound.play("jump", r, me);
      if (r.mounted && r.height === 0 && before.height > 0 && !launched) sound.play("land", r, me);
    }
    lastSeen.set(r.id, { kicking: r.kicking, height: r.height });
  }
  if (lastSeen.size > riders.length * 2) {
    const ids = new Set(riders.map((r) => r.id));
    for (const id of lastSeen.keys()) if (!ids.has(id)) lastSeen.delete(id);
  }
}
