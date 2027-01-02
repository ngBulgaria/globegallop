// Sound: everything is synthesized with Web Audio (oscillators and filtered
// noise), so there are no sound files. Other riders are positional: quieter
// with distance, panned by where they are on screen.
//
// Usage: `sound.unlock()` inside the first tap/key (browsers require a user
// gesture), `sound.update(riders, dt, mudAt)` every frame for hooves, wind
// and rain (`sound.rain`, 0-1), `sound.tow` / `sound.wake` (0-1, the
// slipstream charge and how strong the wake is), `sound.play(name, rider, me)`
// for events.

import { load, save } from "./storage.js";

const MUTE_KEY = "gallop.sound";
const MASTER = 0.8;
/// Others are silent beyond this distance (metres); only the nearest few
/// play hooves.
const HEARING = 60;
const HOOF_VOICES = 6;
/// Hoof rhythm per gait: cycles per second at the gait's own speed, and the
/// beats within one cycle (fractions).
const GAIT_SPEEDS = [3, 8, 15, 25];
const GAIT_RATE = [0.95, 1.5, 1.9, 2.4];
const GAIT_BEATS = [
  [0, 0.25, 0.5, 0.75], // walk: even four-beat
  [0, 0.5], // trot: two-beat
  [0, 0.18, 0.36], // canter: three-beat roll, then a pause
  [0, 0.09, 0.18, 0.27], // gallop: fast four-beat, then a pause
];
// Hoof strikes come many times a second, so a few are recorded at the start
// and played again (M48 D), each time a little higher or lower.
const HOOF_TAKES = 6; // on the road, and as many in mud
const HOOF_LENGTH = 0.2; // s
const HOOF_LOUD = 0.32; // recorded this loud (as your own horse)
const HOOF_PITCH = 0.06; // at most this much higher or lower

export class Sound {
  constructor() {
    this.ctx = null;
    this.muted = load(MUTE_KEY) === "off";
    this.volume = 1; // 0..1, from the settings
    this.hoofPhase = new Map(); // rider id -> phase in cycles
    this.rain = 0; // how hard it rains where I am, 0-1
    this.tow = 0; // slipstream charge, 0-1
    this.wake = 0; // how strongly a wake tows me, 0-1
  }

  /// Creates the audio graph. Call from a user gesture; safe to call again.
  unlock() {
    if (this.ctx) {
      this.ctx.resume?.();
      return;
    }
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return;
    const ctx = new AC();
    this.ctx = ctx;
    this.master = ctx.createGain();
    this.master.gain.value = this.level();
    this.master.connect(ctx.destination);

    // Two seconds of white noise, reused by every noisy sound.
    const len = ctx.sampleRate * 2;
    this.noiseBuf = ctx.createBuffer(1, len, ctx.sampleRate);
    const data = this.noiseBuf.getChannelData(0);
    for (let i = 0; i < len; i++) data[i] = Math.random() * 2 - 1;

    // Wind rushing past: looped noise, filter and level follow speed.
    const wind = ctx.createBufferSource();
    wind.buffer = this.noiseBuf;
    wind.loop = true;
    this.windFilter = ctx.createBiquadFilter();
    this.windFilter.type = "lowpass";
    this.windFilter.frequency.value = 300;
    this.windGain = ctx.createGain();
    this.windGain.gain.value = 0;
    wind.connect(this.windFilter).connect(this.windGain).connect(this.master);
    wind.start();

    // Rain: a hiss of high noise, louder as it rains harder.
    const rain = ctx.createBufferSource();
    rain.buffer = this.noiseBuf;
    rain.loop = true;
    rain.playbackRate.value = 0.7;
    const rainFilter = ctx.createBiquadFilter();
    rainFilter.type = "highpass";
    rainFilter.frequency.value = 2400;
    this.rainGain = ctx.createGain();
    this.rainGain.gain.value = 0;
    rain.connect(rainFilter).connect(this.rainGain).connect(this.master);
    rain.start(0, 0.7);

    // Slipstream: a whoosh rising in pitch as the tow charge fills.
    const tow = ctx.createBufferSource();
    tow.buffer = this.noiseBuf;
    tow.loop = true;
    this.towFilter = ctx.createBiquadFilter();
    this.towFilter.type = "bandpass";
    this.towFilter.Q.value = 2.5;
    this.towFilter.frequency.value = 500;
    this.towGain = ctx.createGain();
    this.towGain.gain.value = 0;
    tow.connect(this.towFilter).connect(this.towGain).connect(this.master);
    tow.start(0, 1.3);

    this.recordHooves(window.OfflineAudioContext).catch(() => {}); // then they are made live, as until it is done

    document.addEventListener("visibilitychange", () => {
      if (document.hidden) ctx.suspend?.();
      else ctx.resume?.();
    });
  }

  /// The master gain: muted, or the volume setting.
  level() {
    return this.muted ? 0 : MASTER * this.volume;
  }

  setMuted(muted) {
    this.muted = muted;
    save(MUTE_KEY, muted ? "off" : "on");
    if (this.master) this.master.gain.setTargetAtTime(this.level(), this.ctx.currentTime, 0.05);
  }

  /// Volume from the settings panel, 0..1.
  setVolume(volume) {
    this.volume = volume;
    if (this.master) this.master.gain.setTargetAtTime(this.level(), this.ctx.currentTime, 0.05);
  }

  toggleMuted() {
    this.setMuted(!this.muted);
    return this.muted;
  }

  /// Every frame: hooves for me and the nearest riders, and the wind.
  /// `riders` as parsed in loop.js (me first); `dt` seconds since the last
  /// frame (0 while paused); `mudAt(s, x)` tells mud from road.
  update(riders, dt, mudAt) {
    if (!this.ctx || this.ctx.state !== "running") return;
    const me = riders[0];
    const t = this.ctx.currentTime;

    const flying = me.height > 0.3;
    const speed = me.mounted ? me.speed : 0;
    const level = dt > 0 ? Math.min(1, (speed / GAIT_SPEEDS[3]) ** 2) * 0.1 + (flying ? 0.08 : 0) : 0;
    this.windGain.gain.setTargetAtTime(level, t, 0.15);
    this.windFilter.frequency.setTargetAtTime(300 + speed * 45 + (flying ? 600 : 0), t, 0.2);
    this.rainGain.gain.setTargetAtTime(dt > 0 ? 0.09 * this.rain : 0, t, 0.4);
    const towing = dt > 0 && me.mounted && this.wake > 0;
    this.towGain.gain.setTargetAtTime(towing ? 0.04 + 0.1 * this.wake * (0.4 + 0.6 * this.tow) : 0, t, 0.12);
    this.towFilter.frequency.setTargetAtTime(500 + 1700 * this.tow, t, 0.15);
    if (dt <= 0) return;

    // Who makes hoof sounds: mounted riders on the ground and loose horses.
    const hooves = [];
    for (const r of riders) {
      // My own horse is heard straight; once I'm thrown, it's heard from where it is.
      const mine = r === me && r.mounted;
      const mounted = r.mounted;
      const s = mounted ? r.s : r.horseS;
      const x = mounted ? r.x : r.horseX;
      const v = mounted ? r.speed : r.horseSpeed;
      if (v < 0.5 || (mounted && r.height > 0.05)) {
        this.hoofPhase.delete(r.id);
        continue;
      }
      const gait = mounted ? r.gait : gaitForSpeed(v);
      const pos = mine ? null : this.where(s, x, me);
      if (!mine && !pos) continue;
      hooves.push({ r, s, x, v, gait, pos, mine, dist: pos ? pos.dist : 0 });
    }
    hooves.sort((a, b) => a.dist - b.dist);
    const playing = new Set();
    for (const h of hooves.slice(0, HOOF_VOICES + 1)) {
      playing.add(h.r.id);
      const rate = GAIT_RATE[h.gait] * Math.max(0.5, Math.min(1.3, h.v / GAIT_SPEEDS[h.gait]));
      const before = this.hoofPhase.get(h.r.id) ?? Math.random();
      const after = before + rate * dt;
      this.hoofPhase.set(h.r.id, after % 1);
      const beats = GAIT_BEATS[h.gait];
      for (let k = Math.floor(before); k <= Math.floor(after); k++) {
        beats.forEach((b, i) => {
          const at = k + b;
          if (at > before && at <= after) {
            const when = t + (at - before) / rate;
            const out = h.mine ? this.master : this.voice(h.pos);
            const loud = (h.mine ? 0.32 : 0.22) * (i === 0 ? 1.15 : 1);
            this.hoofBeat(out, when, loud, mudAt(h.s, h.x));
          }
        });
      }
    }
    for (const id of this.hoofPhase.keys()) if (!playing.has(id)) this.hoofPhase.delete(id);
  }

  /// Plays an event sound at `rider`'s position (heard from `me`), or
  /// straight (not positional) when `rider` is null.
  play(name, rider, me) {
    if (!this.ctx || this.ctx.state !== "running") return;
    let out = this.master;
    if (rider && me && rider.id !== me.id) {
      const pos = this.where(rider.s, rider.x, me);
      if (!pos) return;
      out = this.voice(pos);
    }
    const fx = SOUNDS[name];
    if (fx) fx(this, out, this.ctx.currentTime);
  }

  // ---- Building blocks ------------------------------------------------------

  /// Distance and pan of a point relative to me, or null if out of hearing.
  where(s, x, me) {
    const ds = s - me.s;
    const dx = x - me.x;
    const dist = Math.hypot(ds, dx);
    if (dist > HEARING) return null;
    return { dist, pan: Math.max(-1, Math.min(1, dx / 10)), gain: (1 - dist / HEARING) ** 2 };
  }

  /// A short-lived gain + stereo pan into the master, for one sound.
  voice(pos) {
    const g = this.ctx.createGain();
    g.gain.value = pos.gain;
    if (this.ctx.createStereoPanner) {
      const p = this.ctx.createStereoPanner();
      p.pan.value = pos.pan;
      g.connect(p).connect(this.master);
    } else {
      g.connect(this.master);
    }
    return g;
  }

  /// Filtered noise burst. o: { type, freq, freqEnd, q, gain, attack, dur }
  noise(out, t, o) {
    const ctx = this.ctx;
    const src = ctx.createBufferSource();
    src.buffer = this.noiseBuf;
    src.playbackRate.value = 0.8 + Math.random() * 0.4;
    const f = ctx.createBiquadFilter();
    f.type = o.type ?? "bandpass";
    f.frequency.setValueAtTime(o.freq, t);
    if (o.freqEnd) f.frequency.exponentialRampToValueAtTime(o.freqEnd, t + o.dur);
    f.Q.value = o.q ?? 1;
    const g = envelope(ctx, t, o.gain, o.attack ?? 0.003, o.dur);
    src.connect(f).connect(g).connect(out);
    src.start(t, Math.random() * 1.5);
    src.stop(t + o.dur + 0.05);
  }

  /// Oscillator note. o: { type, freq, freqEnd, gain, attack, dur }
  tone(out, t, o) {
    const ctx = this.ctx;
    const osc = ctx.createOscillator();
    osc.type = o.type ?? "sine";
    osc.frequency.setValueAtTime(o.freq, t);
    if (o.freqEnd) osc.frequency.exponentialRampToValueAtTime(o.freqEnd, t + o.dur);
    const g = envelope(ctx, t, o.gain, o.attack ?? 0.005, o.dur);
    osc.connect(g).connect(out);
    osc.start(t);
    osc.stop(t + o.dur + 0.05);
    return osc;
  }

  /// Records HOOF_TAKES strikes on the road and in mud with an `Offline`
  /// audio context.
  async recordHooves(Offline) {
    if (!Offline) return;
    const { sampleRate } = this.ctx;
    const record = (muddy) => Promise.all(Array.from({ length: HOOF_TAKES }, () => {
      const ctx = new Offline(1, Math.ceil(HOOF_LENGTH * sampleRate), sampleRate);
      const recorder = Object.assign(Object.create(this), { ctx });
      recorder.hoof(ctx.destination, 0, HOOF_LOUD, muddy);
      return ctx.startRendering();
    }));
    const [road, mud] = await Promise.all([record(false), record(true)]);
    this.hoofTakes = { road, mud };
  }

  /// A hoof strike from the recorded ones (`hoof` until they are there).
  hoofBeat(out, t, loud, muddy) {
    if (!this.hoofTakes) return this.hoof(out, t, loud, muddy);
    const takes = muddy ? this.hoofTakes.mud : this.hoofTakes.road;
    const src = this.ctx.createBufferSource();
    src.buffer = takes[Math.floor(Math.random() * takes.length)];
    src.playbackRate.value = 1 + (Math.random() * 2 - 1) * HOOF_PITCH;
    const g = this.ctx.createGain();
    g.gain.value = loud / HOOF_LOUD;
    src.connect(g).connect(out);
    src.start(t);
  }

  /// One hoof strike: a low thump and a click (road), or a dull squelch (mud).
  hoof(out, t, loud, muddy) {
    const jitter = 0.85 + Math.random() * 0.3;
    this.tone(out, t, { freq: 120 * jitter, freqEnd: 55, gain: loud * 0.9, dur: 0.09 });
    if (muddy) {
      this.noise(out, t, { type: "lowpass", freq: 600 * jitter, freqEnd: 250, gain: loud * 0.7, dur: 0.12 });
    } else {
      this.noise(out, t, { freq: 1500 * jitter, q: 1.4, gain: loud * 0.6, dur: 0.045 });
    }
  }

  /// A horse's whinny: a bright, wavering call that rises and falls.
  whinny(out, t, loud = 0.2) {
    const ctx = this.ctx;
    const osc = ctx.createOscillator();
    osc.type = "sawtooth";
    const base = 480 + Math.random() * 120;
    osc.frequency.setValueAtTime(base, t);
    osc.frequency.linearRampToValueAtTime(base * 1.6, t + 0.15);
    osc.frequency.linearRampToValueAtTime(base * 1.45, t + 0.4);
    osc.frequency.linearRampToValueAtTime(base * 0.9, t + 0.85);
    const lfo = ctx.createOscillator();
    lfo.frequency.value = 11;
    const depth = ctx.createGain();
    depth.gain.value = 35;
    lfo.connect(depth).connect(osc.frequency);
    const f = ctx.createBiquadFilter();
    f.type = "lowpass";
    f.frequency.value = 1900;
    f.Q.value = 3;
    const g = envelope(ctx, t, loud, 0.04, 0.9);
    osc.connect(f).connect(g).connect(out);
    for (const o of [osc, lfo]) {
      o.start(t);
      o.stop(t + 0.95);
    }
  }

  thud(out, t, loud) {
    this.tone(out, t, { freq: 95, freqEnd: 42, gain: loud, dur: 0.25 });
    this.noise(out, t, { type: "lowpass", freq: 900, gain: loud * 0.7, dur: 0.2 });
  }

  chime(out, t, notes, loud = 0.2, step = 0.07, type = "sine") {
    notes.forEach((freq, i) => {
      this.tone(out, t + i * step, { type, freq, gain: loud, dur: i === notes.length - 1 ? 0.5 : 0.28 });
    });
  }
}

/// Event sounds by name: (sound, output node, start time).
const SOUNDS = {
  kick: (a, out, t) => a.noise(out, t, { freq: 1800, freqEnd: 450, q: 0.8, gain: 0.35, dur: 0.16 }),
  unseat: (a, out, t) => {
    a.thud(out, t, 0.75);
    a.whinny(out, t + 0.08);
  },
  fall: (a, out, t) => {
    a.thud(out, t, 0.55);
    a.whinny(out, t + 0.1, 0.16);
  },
  jump: (a, out, t) => a.noise(out, t, { freq: 800, freqEnd: 1600, q: 0.7, gain: 0.18, attack: 0.03, dur: 0.22 }),
  land: (a, out, t) => a.thud(out, t, 0.3),
  trampled: (a, out, t) => a.thud(out, t, 0.5),
  orb: (a, out, t) => a.chime(out, t, [1318, 1976, 2637], 0.18),
  shield: (a, out, t) => {
    for (const freq of [220, 330]) a.tone(out, t, { freq, gain: 0.14, attack: 0.08, dur: 0.75 });
    a.tone(out, t, { type: "triangle", freq: 660, freqEnd: 990, gain: 0.08, attack: 0.05, dur: 0.5 });
  },
  thunder: (a, out, t) => {
    a.noise(out, t, { type: "highpass", freq: 2200, gain: 0.45, dur: 0.08 });
    a.noise(out, t, { type: "lowpass", freq: 500, freqEnd: 120, gain: 0.6, attack: 0.01, dur: 1.1 });
    a.tone(out, t, { type: "sawtooth", freq: 70, freqEnd: 38, gain: 0.18, dur: 0.45 });
  },
  wind: (a, out, t) => a.noise(out, t, { freq: 400, freqEnd: 2400, q: 0.9, gain: 0.35, attack: 0.2, dur: 0.75 }),
  vine: (a, out, t) => {
    for (let k = 0; k < 6; k++) {
      a.noise(out, t + k * 0.06, { type: "highpass", freq: 2800, gain: 0.14, dur: 0.05 });
    }
  },
  block: (a, out, t) => {
    a.tone(out, t, { freq: 1250, gain: 0.25, dur: 0.45 });
    a.tone(out, t, { freq: 1875, gain: 0.12, dur: 0.35 });
    a.thud(out, t, 0.25);
  },
  shatter: (a, out, t) => {
    a.noise(out, t, { type: "highpass", freq: 1500, gain: 0.4, dur: 0.35 });
    a.tone(out, t, { type: "sawtooth", freq: 900, freqEnd: 260, gain: 0.12, dur: 0.3 });
  },
  stumble: (a, out, t) => {
    a.noise(out, t, { type: "lowpass", freq: 700, freqEnd: 280, gain: 0.4, dur: 0.22 });
    a.tone(out, t, { freq: 300, freqEnd: 120, gain: 0.18, dur: 0.18 });
  },
  rock: (a, out, t) => {
    a.tone(out, t, { freq: 190, freqEnd: 85, gain: 0.6, dur: 0.16 });
    a.noise(out, t, { freq: 2600, q: 1.5, gain: 0.45, dur: 0.03 });
  },
  launch: (a, out, t) => a.noise(out, t, { freq: 600, freqEnd: 1500, q: 0.6, gain: 0.25, attack: 0.1, dur: 0.55 }),
  landing: (a, out, t) => {
    a.tone(out, t, { freq: 80, freqEnd: 38, gain: 0.8, dur: 0.32 });
    a.noise(out, t, { type: "lowpass", freq: 800, gain: 0.5, dur: 0.25 });
  },
  boost: (a, out, t) => a.chime(out, t, [880, 1320], 0.16, 0.08),
  // Lasso: swung round twice and let go; a rope pulled tight where it
  // catches somebody, a swish past where it misses.
  lasso: (a, out, t) => {
    a.noise(out, t, { freq: 500, freqEnd: 1100, q: 1.4, gain: 0.25, attack: 0.05, dur: 0.16 });
    a.noise(out, t + 0.15, { freq: 600, freqEnd: 1300, q: 1.4, gain: 0.3, attack: 0.05, dur: 0.16 });
    a.noise(out, t + 0.3, { freq: 900, freqEnd: 2800, q: 1, gain: 0.35, attack: 0.03, dur: 0.45 });
  },
  snap: (a, out, t) => {
    a.noise(out, t, { type: "highpass", freq: 2400, gain: 0.5, dur: 0.05 });
    a.tone(out, t, { type: "triangle", freq: 320, freqEnd: 110, gain: 0.35, dur: 0.2 });
  },
  swish: (a, out, t) => a.noise(out, t, { freq: 2200, freqEnd: 700, q: 1.2, gain: 0.3, attack: 0.04, dur: 0.3 }),
  pad: (a, out, t) => {
    a.noise(out, t, { freq: 500, freqEnd: 3000, q: 1.2, gain: 0.3, attack: 0.02, dur: 0.35 });
    a.tone(out, t, { freq: 440, freqEnd: 880, gain: 0.15, dur: 0.25 });
  },
  // Slung out of a slipstream: a snap and a rising rush.
  slingshot: (a, out, t) => {
    a.noise(out, t, { type: "highpass", freq: 2000, gain: 0.35, dur: 0.06 });
    a.noise(out, t + 0.02, { freq: 700, freqEnd: 3200, q: 1.1, gain: 0.35, attack: 0.03, dur: 0.5 });
    a.tone(out, t, { type: "triangle", freq: 330, freqEnd: 990, gain: 0.12, dur: 0.3 });
  },
  score: (a, out, t) => a.chime(out, t, [1046, 1568], 0.22, 0.05),
  fanfare: (a, out, t) => a.chime(out, t, [523, 659, 784, 1046], 0.2, 0.09, "triangle"),
  // Races (M19 D): 3, 2, 1 on one note and GO on the octave above; a new
  // lap; the bell for the last one; crossing the line, and crossing it first.
  count: (a, out, t) => a.tone(out, t, { type: "triangle", freq: 523, gain: 0.3, dur: 0.22 }),
  go: (a, out, t) => {
    for (const freq of [1046, 1568]) a.tone(out, t, { type: "triangle", freq, gain: 0.22, dur: 0.7 });
  },
  lap: (a, out, t) => a.chime(out, t, [784, 1046, 1318], 0.2, 0.08),
  lastLap: (a, out, t) => {
    for (let k = 0; k < 4; k++) {
      // A hand bell: its note and two partials that don't quite fit it.
      a.tone(out, t + k * 0.2, { freq: 1480, gain: 0.2, dur: 0.6 });
      a.tone(out, t + k * 0.2, { freq: 3537, gain: 0.08, dur: 0.35 });
      a.tone(out, t + k * 0.2, { freq: 5890, gain: 0.04, dur: 0.15 });
    }
  },
  finish: (a, out, t) => a.chime(out, t, [659, 784, 1046], 0.2, 0.12, "triangle"),
  win: (a, out, t) => {
    a.chime(out, t, [523, 523, 523, 659, 784], 0.2, 0.13, "triangle");
    for (const freq of [523, 659, 784, 1046]) {
      a.tone(out, t + 0.75, { type: "triangle", freq, gain: 0.13, attack: 0.02, dur: 1.2 });
    }
  },
  respawn: (a, out, t) => a.chime(out, t, [660, 990], 0.12, 0.08),
  // A tree giving way: creaking wood, then cracks.
  creak: (a, out, t) => {
    a.tone(out, t, { type: "sawtooth", freq: 140, freqEnd: 90, gain: 0.12, attack: 0.15, dur: 0.8 });
    for (let k = 0; k < 4; k++) a.noise(out, t + 0.5 + k * 0.09, { freq: 1600, q: 2, gain: 0.25, dur: 0.05 });
  },
  treeCrash: (a, out, t) => {
    a.tone(out, t, { freq: 70, freqEnd: 32, gain: 0.9, dur: 0.5 });
    a.noise(out, t, { type: "lowpass", freq: 1200, freqEnd: 300, gain: 0.7, dur: 0.6 });
    a.noise(out, t + 0.05, { type: "highpass", freq: 3000, gain: 0.25, dur: 0.5 }); // leaves
  },
  rockfall: (a, out, t) => {
    a.noise(out, t, { type: "lowpass", freq: 350, freqEnd: 120, gain: 0.7, attack: 0.2, dur: 1.4 });
    for (let k = 0; k < 6; k++) a.tone(out, t + 0.2 + k * 0.17, { freq: 160 + k * 17, freqEnd: 70, gain: 0.3, dur: 0.12 });
  },
  // Cattle charging: drumming hooves over a low rumble, now and then a bellow.
  stampede: (a, out, t) => {
    a.noise(out, t, { type: "lowpass", freq: 240, freqEnd: 170, gain: 0.55, attack: 0.2, dur: 1.3 });
    for (let k = 0; k < 9; k++) {
      a.tone(out, t + k * 0.12 + Math.random() * 0.05, { freq: 90 + Math.random() * 35, freqEnd: 48, gain: 0.28, dur: 0.1 });
    }
    if (Math.random() < 0.4) {
      const base = 120 + Math.random() * 30;
      a.tone(out, t + 0.2, { type: "sawtooth", freq: base, freqEnd: base * 0.8, gain: 0.06, attack: 0.15, dur: 0.9 });
      a.tone(out, t + 0.2, { type: "triangle", freq: base * 2, freqEnd: base * 1.5, gain: 0.05, attack: 0.15, dur: 0.8 });
    }
  },
  splash: (a, out, t) => {
    a.noise(out, t, { freq: 900, freqEnd: 300, q: 0.7, gain: 0.7, attack: 0.01, dur: 0.6 });
    a.noise(out, t + 0.1, { type: "highpass", freq: 2500, gain: 0.3, dur: 0.7 });
    a.whinny(out, t + 0.15, 0.14);
  },
};

function envelope(ctx, t, peak, attack, dur) {
  const g = ctx.createGain();
  g.gain.setValueAtTime(0.0001, t);
  g.gain.linearRampToValueAtTime(Math.max(0.0002, peak), t + attack);
  g.gain.exponentialRampToValueAtTime(0.0001, t + Math.max(attack + 0.01, dur));
  return g;
}

function gaitForSpeed(v) {
  return v < 5 ? 0 : v < 11 ? 1 : v < 18 ? 2 : 3;
}

