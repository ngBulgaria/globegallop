// Riding tips (M13 C, user decision: tips while riding, which can be
// switched off before riding; replaces a tutorial screen). One short tip at
// a time, when it matters: a rider beside you, a rock ahead, a spell in
// hand... The game keeps going and nothing has to be tapped away; the
// control the tip is about pulses. A tip is learned once the player does
// what it teaches, or after it has shown 3 times; learned tips are kept with
// the settings (settings.js `learned`).

const SHOW_S = 5; // each tip stays this long
const GAP_S = 10; // at least this long between two tips
const MAX_SHOWS = 3;

/// The tips, in priority order. `when(st)` says whether it fits the moment
/// (`st` as in Tips.update); `text(k, touch)` gets the first bound key per
/// action and whether this is a touch screen; `controls` pulse while it
/// shows. Learned through `Tips.did(id)` unless `once` (then on showing).
export const TIPS = [
  {
    id: "steer",
    when: (st) => st.mounted && st.rideTime > 2,
    text: (k, touch) =>
      touch
        ? "You ride flat out: ◀ ▶ steer, tap BRAKE to slow down, tap again for more"
        : `You ride flat out: ${k.left} ${k.right} steer, tap ${k.brake} to brake, again for more`,
    controls: ["btn-left", "btn-right", "btn-brake"],
  },
  {
    id: "kick",
    when: (st) => st.mounted && st.kickTarget && st.canKick,
    text: (k, touch) => (touch ? "A rider beside you: KICK!" : `A rider beside you: kick (${k.kick})!`),
    controls: ["btn-kick"],
  },
  {
    id: "jump",
    when: (st) => st.mounted && st.rockAhead,
    text: (k, touch) => `Rock ahead: steer round it or ${touch ? "JUMP" : `jump (${k.jump})`}`,
    controls: ["btn-jump"],
  },
  {
    id: "magic",
    when: (st) => st.mounted && st.spellHeld > 2,
    text: (k, touch) => `You have a spell: ${touch ? "MAGIC" : `${k.magic}`} casts it, then grab another orb`,
    controls: ["btn-magic"],
  },
  {
    id: "slipstream",
    when: (st) => st.mounted && st.drafting,
    text: () => "Slipstream! Stay right behind to charge up, then pull out to sling past",
  },
  {
    id: "boost",
    when: (st) => st.mounted && st.bonusAhead,
    text: () => "Blue pads boost you; land a ramp with the steering centred for more",
  },
  {
    id: "cliff",
    when: (st) => st.mounted && st.cliffAhead,
    text: () => "Cliff ahead: hit it fast with the steering centred for a big landing",
  },
  {
    id: "down",
    when: (st) => !st.mounted,
    text: () => "Knocked off: your streak starts again. Run back to your horse, or a fresh one comes in 5 s",
    once: true,
  },
  {
    id: "standings",
    when: (st) => st.mounted && st.rideTime > 60,
    text: () => "Top left: the leader and the riders just ahead of and behind you. Bots ride in grey, marked ™",
    once: true,
  },
];

const byId = new Map(TIPS.map((t) => [t.id, t]));

export class Tips {
  /// el: the tip bubble; settings: the Settings (for `tips`, `learned`,
  /// `learn`, `keys`); keyLabel: code → label; touch(): touch screen now.
  constructor({ el, settings, keyLabel, touch }) {
    this.el = el;
    this.settings = settings;
    this.keyLabel = keyLabel;
    this.touch = touch;
    this.current = null; // { tip, until }
    this.nextAt = 0; // no new tip before this (performance.now ms)
    this.shows = new Map(); // tip id -> times shown this visit
    this.steered = new Set(); // "left", "right", "brake" seen (the steer tip)
  }

  /// A ride starts: the first tip may come soon.
  start(now) {
    this.nextAt = now;
    this.hide();
  }

  stop() {
    this.hide();
  }

  learned(id) {
    return this.settings.values.learned.includes(id);
  }

  /// The player did something a tip teaches. Steering both ways and braking
  /// ("left", "right", "brake") together learn the steer tip.
  did(what) {
    if (what === "left" || what === "right" || what === "brake") {
      this.steered.add(what);
      if (this.steered.size < 3) return;
      what = "steer";
    }
    if (!byId.has(what) || this.learned(what)) return;
    this.settings.learn(what);
    if (this.current?.tip.id === what) this.hide();
  }

  /// Every frame while riding. st: { mounted, rideTime (s), kickTarget,
  /// canKick, rockAhead, spellHeld (s), drafting, bonusAhead, cliffAhead }.
  update(now, st) {
    if (!this.settings.values.tips) {
      this.hide();
      return;
    }
    if (this.current && now >= this.current.until) {
      this.hide();
      this.nextAt = now + GAP_S * 1000;
    }
    if (this.current || now < this.nextAt) return;
    const tip = TIPS.find((t) => !this.learned(t.id) && t.when(st));
    if (tip) this.show(tip, now);
  }

  show(tip, now) {
    const k = Object.fromEntries(Object.entries(this.settings.keys).map(([a, codes]) => [a, this.keyLabel(codes[0]) || "—"]));
    this.el.querySelector(".tip-text").textContent = tip.text(k, this.touch());
    this.el.hidden = false;
    this.current = { tip, until: now + SHOW_S * 1000 };
    for (const id of tip.controls ?? []) document.getElementById(id)?.classList.add("hint");
    const shown = (this.shows.get(tip.id) ?? 0) + 1;
    this.shows.set(tip.id, shown);
    if (tip.once || shown >= MAX_SHOWS) this.settings.learn(tip.id);
  }

  hide() {
    if (this.current) {
      for (const id of this.current.tip.controls ?? []) document.getElementById(id)?.classList.remove("hint");
    }
    this.current = null;
    this.el.hidden = true;
  }
}
