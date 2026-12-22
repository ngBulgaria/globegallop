// The mood of the weather (M39 C): what rain does to the light, the fog, the
// sky, the road and the lamps. All of it is numbers the shaders read
// (`weather`), never another shader, so rain setting in doesn't stop the
// picture. In fair weather everything is as the region has it.

import * as THREE from "../vendor/three/three.module.js";
import { mix } from "./track.js";

/// What the shaders read, shared by every material that needs it: how wet
/// the road is (0-1), how strongly lamps and neon shine (1: in fair
/// weather), how much the sun shows (0-1), how much the clouds' shadows do
/// (0-1), and the sky as it is now, for what mirrors it (sky.js skyMirror):
/// overhead, at the horizon, the sun's colour.
export const weather = {
  wet: { value: 0 },
  lights: { value: 1 },
  clear: { value: 1 },
  clouds: { value: 1 },
  skyTop: { value: new THREE.Color() },
  skyHorizon: { value: new THREE.Color() },
  skySun: { value: new THREE.Color() },
};

export const FOG_NEAR = 140; // m: where the fog starts in fair weather...
export const FOG_NEAR_RAIN = 50; // ...and in full rain (sky.js: the nearer, the less the sun glows in it)

// Everything in full rain, times what it is in fair weather.
const RAIN = {
  sun: 0.4, // the sun's light...
  sky: 1.4, // ...and the sky's (greyer, so dimmer all the same): flat ground gets about 60 % of the light
  shade: 0.4, // how dark shadows are...
  soft: 1.8, // ...and how soft
  fogFar: 0.8, // where the fog ends
  lights: 1.8, // lamps, neon and lit windows
};
const SUN_HIDDEN = 0.95; // of the sun's disc, halo and glints
const GREY = 0.75; // colours of the sky and the air go this far toward grey...
const GREY_TINT = [0.76, 0.8, 0.86]; // ...a dim, cool one, times how light they are

/// How it all is with `rain` (0-1).
export function moodOf(rain) {
  const mood = { clear: 1 - SUN_HIDDEN * rain, clouds: 1 - rain, fogNear: FOG_NEAR + (FOG_NEAR_RAIN - FOG_NEAR) * rain };
  for (const [name, full] of Object.entries(RAIN)) mood[name] = 1 + (full - 1) * rain;
  return mood;
}

/// A colour of the sky or the air (sRGB 0-255) under rain clouds.
export function greyed(c, rain) {
  if (rain <= 0) return c;
  const light = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
  return mix(c, GREY_TINT.map((t) => t * light), GREY * rain);
}

// How fast it follows where you are (1/s; where it rains fades over 60 m
// already: world.js rainAt), and how fast the road gets wet and dries: it
// still shines for a while once the sun is back.
const RAIN_RATE = 2;
const WET_RATE = 1.2;
const DRY_RATE = 0.15;
const CLOSE = 0.003; // this near is there

/// The rain (or how wet the road is) `dt` s later on its way from `now` to
/// `target`, each way at its own rate (1/s).
function follow(now, target, up, down, dt) {
  const next = now + (target - now) * (1 - Math.exp(-(target > now ? up : down) * dt));
  return Math.abs(target - next) < CLOSE ? target : next;
}

/// The rain and the wet road over time.
export class Weather {
  constructor() {
    this.rain = 0;
    this.wet = 0;
  }

  /// `dt` s on, with rain `target` (0-1) falling where the camera is; `jump`:
  /// somewhere else all at once, so it is as it is there. Returns the mood.
  step(target, dt, jump = false) {
    this.rain = jump ? target : follow(this.rain, target, RAIN_RATE, RAIN_RATE, dt);
    this.wet = jump ? target : follow(this.wet, target, WET_RATE, DRY_RATE, dt);
    const mood = moodOf(this.rain);
    weather.wet.value = this.wet;
    weather.lights.value = mood.lights;
    weather.clear.value = mood.clear;
    weather.clouds.value = mood.clouds;
    return mood;
  }
}
