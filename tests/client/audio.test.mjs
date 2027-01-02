import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

const dir = new URL("../../client/js/", import.meta.url);
const { Sound } = await import(new URL("audio.js", dir));

/// A Web Audio stand-in that counts what is started, and refuses what a
/// browser refuses: exponential ramps to 0, and values that aren't numbers.
function fakeContext() {
  const ctx = { state: "running", currentTime: 1, sampleRate: 48_000, started: 0 };
  const param = () => ({
    setValueAtTime: (v, t) => assert.ok(Number.isFinite(v) && Number.isFinite(t)),
    linearRampToValueAtTime: (v, t) => assert.ok(Number.isFinite(v) && Number.isFinite(t)),
    exponentialRampToValueAtTime: (v, t) => assert.ok(v > 0 && Number.isFinite(t)),
  });
  const node = () => ({
    connect: (to) => to,
    start: () => ctx.started++,
    stop() {},
    frequency: param(), Q: param(), gain: param(), playbackRate: param(),
  });
  for (const kind of ["Gain", "Oscillator", "BufferSource", "BiquadFilter"]) ctx[`create${kind}`] = node;
  return ctx;
}

/// Every name some script plays: `play("x")`, `play(y ? "x" : "z")`, and
/// `c.at("x", id)` in events.js.
function played() {
  const names = new Set();
  for (const file of readdirSync(dir).filter((f) => f.endsWith(".js") && f !== "audio.js")) {
    const text = readFileSync(new URL(file, dir), "utf8");
    for (const [, args] of text.matchAll(/\b(?:sound\??\.play|c\.at)\(([^,;]*)/g)) {
      for (const [, name] of args.replace(/[=!]==? *"[^"]*"/g, "").matchAll(/"(\w+)"/g)) names.add(name);
    }
  }
  return [...names];
}

test("every sound the scripts play exists and makes a sound", () => {
  const names = played();
  for (const name of ["count", "go", "lap", "lastLap", "finish", "win", "unseat"]) {
    assert.ok(names.includes(name), `${name} is played somewhere`);
  }
  for (const name of names) {
    const sound = new Sound();
    sound.ctx = fakeContext();
    sound.master = {};
    sound.play(name);
    assert.ok(sound.ctx.started > 0, `no sound called "${name}"`);
  }
});

test("hooves are recorded once and played from the recordings", async () => {
  const sound = new Sound();
  sound.ctx = fakeContext();
  sound.master = {};
  sound.hoofBeat(sound.master, 1, 0.3, false);
  assert.equal(sound.ctx.started, 2, "until then made live: a thump and a click");
  const recorded = [];
  function Offline(channels, length, rate) {
    const ctx = Object.assign(fakeContext(), { destination: {}, length, rate });
    ctx.startRendering = async () => ({ take: recorded.push(ctx) });
    return ctx;
  }
  await sound.recordHooves(Offline);
  assert.equal(recorded.length, 12);
  for (const { started, length, rate } of recorded) assert.deepEqual([started, length, rate], [2, 9600, 48_000]);
  assert.equal(sound.ctx.started, 2, "nothing heard while recording");
  for (const muddy of [false, true]) sound.hoofBeat(sound.master, 1, 0.3, muddy);
  assert.equal(sound.ctx.started, 4, "one sound a strike");
  // No recording in this browser: still live.
  const plain = new Sound();
  await plain.recordHooves(undefined);
  assert.equal(plain.hoofTakes, undefined);
});
