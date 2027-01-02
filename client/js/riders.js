// The riders and their horses: how each moves from frame to frame (gait, lean, the
// turn of its neck), its models, shadows, hoof prints and dust (render.js calls
// `animate`, `draw` and `kickUpDust` every frame).

import { SPLASH } from "./dust.js";
import { BUBBLE_UP } from "./effects.js";
import { ease } from "./camera.js";
import { CAMERA_BACK } from "./cameras.js";
import { SHADOWS_RIDERS } from "./graphics.js";
import {
  createHorse, createPerson, hoofAt, landings, lookFor, poseHorse, posePerson, posedOnFrame, setDetail,
} from "./models.js";
import { wind } from "./nature.js";
import { FX_SHIELD, FX_STUMBLE, FX_THUNDER, FX_THUNDER_KICK } from "./overlay.js";
import { IN_MUD, IN_SAND, IN_SNOW } from "./prints.js";
import { SHADOW_DIR, SHADOW_REACH } from "./sky.js";
import { DESERT, SNOW, WATER_DOWN } from "./track.js";
import * as turning from "./turning.js";

const STRIDE_BY_GAIT = [1.6, 2.2, 2.8, 3.4]; // m per gait cycle
const RUN_STRIDE = 1.3; // m per running stride on foot
const HORSE_REAR_TIME = 1.0; // s, a horse rears after losing its rider
const TUMBLE_SPIN = 9; // rad/s while a thrown rider tumbles
// A horse's shadow (M24 C): a soft one under it, nudged away from the sun,
// and a longer, fainter one cast away from the sun, reaching farther the
// higher it jumps.
const SHADOW_NUDGE = 0.3; // m
// The blob a horse casts away from the sun where no real shadow falls: its
// middle and half its length this many metres per SHADOW_REACH (how far
// shadows reach per metre of height) away from the horse.
const CAST_FROM = 0.75;
const CAST_LENGTH = 0.7;
// Hoof dust (M24 C) from horses at a canter or gallop near the camera: how
// much by region kind (as PALETTES; 0: a paved road raises none), coloured
// like the road (snow: like snow); splashes in rain, spatters in mud.
const DUST = [1, 1.3, 1.1, 0.6, 0, 0.3, 1];
export const DUST_NEAR = 40; // m from the player
const PRINTS_TO = 45; // m ahead of the camera horses leave prints (prints.js)
const DUST_RATE = 16; // puffs a second at a gallop (half at a canter)
const DUST_MAX = 300; // puffs alive when hooves raise no more (dust.js has DUST_SLOTS)

export class Riders {
  /// `stage`: the renderer, for its scene, the road near the camera and what
  /// places things on it.
  constructor(stage) {
    this.stage = stage;
    this.meshes = new Map(); // rider id -> { key, horse, person }
    this.clear();
  }

  /// Nothing left of the moment before: we are somewhere else.
  clear() {
    this.anim = new Map(); // rider id -> animation state
  }

  /// Per-rider gait phase, lean, heading and loose-horse phase, driven by
  /// movement.
  /// `steer`: what the player presses now (null: nobody plays).
  animate(riders, frameDt, steer) {
    const { stage } = this;
    for (const r of riders) {
      let a = this.anim.get(r.id);
      if (!a) {
        a = { phase: Math.random() * 6, horsePhase: 0, lean: 0, yaw: 0, turn: 0, s: r.s, x: r.x, horseS: r.horseS,
          mounted: r.mounted, downFor: r.mounted ? 0 : HORSE_REAR_TIME, spin: 0 };
        this.anim.set(r.id, a);
      }
      a.frame = stage.frameNo;
      if (frameDt > 0) {
        const ds = r.s - a.s;
        const dHorse = r.horseS - a.horseS;
        if (Math.abs(ds) < 30) {
          const stride = r.mounted ? STRIDE_BY_GAIT[r.gait] : RUN_STRIDE;
          if (r.mounted || r.running) a.phase += (Math.abs(ds) / stride) * Math.PI * 2;
          const vx = (r.x - a.x) / frameDt;
          // It leans into its turn, points where it goes, and its neck and
          // rider go first: yours in the very frame you press (M41 A).
          const curve = r.mounted && r.height === 0 ? stage.track.smoothCurve(r.s) : 0;
          const pressed = steer !== null && r.id === stage.playerId ? steer : turning.steeringOf(vx, r.speed, curve);
          const turn = r.mounted ? turning.lookFor(pressed, r.speed, curve) : 0;
          a.turn = ease(a.turn, turn, turning.turnRate(a.turn, turn), frameDt);
          a.lean = ease(a.lean, r.mounted ? turning.leanFor(vx, r.speed, curve) : 0, turning.LEAN_RATE, frameDt);
          a.yaw = ease(a.yaw, r.mounted ? turning.yawFor(vx, r.speed) : 0, turning.YAW_RATE, frameDt);
        }
        if (!r.mounted && Math.abs(dHorse) < 30) a.horsePhase += (Math.abs(dHorse) / 2.6) * Math.PI * 2;
        if (r.mounted) a.horsePhase = a.phase;
        if (!r.mounted && !r.running) a.phase += frameDt * 3; // stunned stars keep spinning
      }
      a.downFor = r.mounted ? 0 : a.mounted ? 0 : a.downFor + frameDt;
      a.mounted = r.mounted;
      // A thrown rider cartwheels while still sliding forward.
      a.spin = !r.mounted && r.speed > 0.5 && !r.running ? a.spin + frameDt * TUMBLE_SPIN : 0;
      a.s = r.s;
      a.x = r.x;
      a.horseS = r.horseS;
    }
    for (const [id, a] of this.anim) if (a.frame !== stage.frameNo) this.anim.delete(id);
  }

  /// Every rider and horse of this frame, with their shadows, prints and spells.
  draw(view, now) {
    const { stage } = this;
    const { world } = stage;
    stage.auras.begin(now);
    for (const r of view.riders) {
      const look = lookFor(r.id, r.id === stage.playerId, view.isBot(r.id));
      let entry = this.meshes.get(r.id);
      if (!entry || entry.key !== look.key) {
        if (entry) this.removeMeshes(entry);
        entry = { key: look.key, horse: createHorse(look), person: createPerson(look) };
        entry.horse.receiveShadow = entry.person.receiveShadow = false;
        this.meshes.set(r.id, entry);
        stage.scene.add(entry.horse, entry.person);
      }
      entry.frame = stage.frameNo;
      const a = this.anim.get(r.id);
      entry.horse.castShadow = entry.person.castShadow = stage.look.shadows >= SHADOWS_RIDERS;
      setDetail(entry.horse, (r.mounted ? r.s : r.horseS) - stage.camU);
      setDetail(entry.person, r.s - stage.camU);
      const fx = r.mounted ? r.effects : 0;
      // Stumbling: the horse lurches from side to side.
      const wobble = fx & FX_STUMBLE ? Math.sin(now * 28) * 0.5 : 0;
      if (r.mounted) {
        const kickAmount = !r.kicking ? 0
          : r.kickTime < world.kickWindup ? r.kickTime / world.kickWindup
            : Math.max(0, 1 - (r.kickTime - world.kickWindup) / (world.kickDuration - world.kickWindup));
        // Riding up a ramp (too slowly to fly off it, or just before the lip).
        const lift = r.height > 0 ? r.height : stage.rampLift(r.s, r.x);
        stage.placeObject(entry.horse, r.s, r.x, lift, a.yaw, -(a.lean + wobble * 0.12));
        if (fx & FX_SHIELD) {
          const x = r.x + Math.sin(a.lean) * BUBBLE_UP;
          stage.placeObject(stage.auras.shield(), r.s, x, lift + BUBBLE_UP, a.yaw, -a.lean);
        }
        if (fx & FX_THUNDER) {
          const { mesh, yaw } = stage.auras.sparks(r.id);
          stage.placeObject(mesh, r.s, r.x + Math.sin(a.lean) * BUBBLE_UP, lift, yaw);
        }
        if (this.toPose(entry.horse, r, view)) poseHorse(entry.horse, {
          phase: a.phase, gait: r.gait, speed: r.speed, tuck: Math.min(1, r.height * 4), kick: kickAmount,
          kickSide: r.kickSide, horseKick: (fx & FX_THUNDER_KICK) !== 0, turn: a.turn,
          time: now + r.id, wind: wind.strength.value,
          riderless: view.broadcast && r.id === stage.cameras.eyesOf, // we look through their eyes
        });
        entry.person.visible = false;
        entry.person.userData.posedAs = null;
        this.pressPrints(r, a);
        this.horseShadow(r.s, r.x, lift, Math.max(0.4, 1 - lift * 0.15), a.yaw);
      } else {
        // A horse that just lost its rider rears up once.
        const rear = a.downFor < HORSE_REAR_TIME ? Math.sin((a.downFor / HORSE_REAR_TIME) * Math.PI) : 0;
        // Fell through a broken bridge: horse and rider are in the river.
        const sunk = stage.inHole(r.s, r.x) ? 0.4 - WATER_DOWN : 0;
        // Straightening up from the turn it was in.
        stage.placeObject(entry.horse, r.horseS, r.horseX, sunk, a.yaw, -a.lean);
        if (this.toPose(entry.horse, r, view)) poseHorse(entry.horse, {
          phase: a.horsePhase, gait: gaitForSpeed(r.horseSpeed), speed: r.horseSpeed, rear, riderless: true,
          time: now + r.id, wind: wind.strength.value,
        });
        if (!sunk) this.horseShadow(r.horseS, r.horseX, 0, 1, 0);
        const back = r.horseS - r.s < 0;
        const mode = a.spin ? "tumble" : r.running ? "run" : "lie";
        stage.placeObject(entry.person, r.s, r.x, sunk, mode === "run" && back ? Math.PI : 0);
        if (this.toPose(entry.person, r, view)) posePerson(entry.person, { phase: a.phase, mode, spin: a.spin });
        entry.person.visible = true;
        if (!sunk) stage.blob(r.s, r.x, 0.4, mode === "lie" ? 0.9 : 0.4);
      }
    }
    stage.auras.end();
    for (const [id, entry] of this.meshes) {
      if (entry.frame === stage.frameNo) continue;
      this.removeMeshes(entry);
      this.meshes.delete(id);
    }
  }

  /// Is the horse or person `mesh` of rider `r`, just placed, posed this
  /// frame? Not out of view, and far off every other frame will do (M48 C);
  /// at once when it comes into view, falls or is mounted again. The
  /// broadcast cameras zoom in: for them every frame.
  toPose(mesh, r, view) {
    const { stage } = this;
    const was = mesh.userData.posedAs;
    const seen = stage.inView(mesh.position);
    mesh.userData.posedAs = seen ? r.mounted : null;
    return seen && (view.broadcast || was !== r.mounted
      || posedOnFrame(r.id, mesh.position.distanceTo(stage.camera.position), stage.frameNo));
  }

  removeMeshes(entry) {
    const { stage } = this;
    stage.scene.remove(entry.horse, entry.person);
    entry.horse.skeleton.dispose();
    entry.person.skeleton.dispose();
  }

  /// How far rider `id`'s horse leans now (rad, positive: right).
  leanOf(id) {
    return this.anim.get(id)?.lean ?? 0;
  }

  /// A horse's shadows at s, x (`height` m up, `shrink` 0-1 in the air,
  /// facing `yaw`): the soft one under it and the one it casts away from the sun.
  horseShadow(s, x, height, shrink, yaw) {
    const { stage } = this;
    const th = stage.at(s, x, 0).th;
    // The shadow's way in the road's terms: along it and to the right.
    const along = SHADOW_DIR[0] * Math.sin(th) - SHADOW_DIR[1] * Math.cos(th);
    const across = SHADOW_DIR[0] * Math.cos(th) + SHADOW_DIR[1] * Math.sin(th);
    stage.blob(s + along * SHADOW_NUDGE, x + across * SHADOW_NUDGE, 0.55 * shrink, 1.25 * shrink, yaw);
    if (stage.inShadowMap(s)) return; // the sun casts a real one
    const reach = (CAST_FROM + height) * SHADOW_REACH;
    stage.blob(s + along * reach, x + across * reach, 0.42 * shrink, CAST_LENGTH * SHADOW_REACH,
      -Math.atan2(across, along));
  }

  /// The prints of the hooves of rider `r` that came down since the last
  /// frame (`a`: its animation), where the ground is soft (prints.js).
  pressPrints(r, a) {
    const { stage } = this;
    const before = a.printed ?? a.phase;
    a.printed = a.phase;
    if (!stage.look.prints || r.height > 0 || r.s < stage.camU - 2 || r.s > stage.camU + PRINTS_TO) return;
    for (const leg of landings(r.gait, before, a.phase)) {
      const [ahead, aside] = hoofAt(r.gait, leg);
      const [s, x] = [r.s + ahead, r.x + aside];
      const region = stage.regionAt(s);
      const kind = stage.inMud(s, x) ? IN_MUD : region === SNOW ? IN_SNOW : region === DESERT ? IN_SAND : null;
      if (kind === null || stage.track.riverAt(s) || stage.rampLift(s, x)) continue;
      const p = stage.at(s, x, 0);
      const slope = stage.track.smoothSlope(s);
      const flat = 1 / Math.hypot(1, slope);
      const th = p.th - a.yaw;
      stage.prints.add(stage.origin, p.x, p.y, p.z, [Math.sin(th) * flat, slope * flat, -Math.cos(th) * flat], kind);
    }
  }

  /// Hoof dust behind horses at a canter or gallop near the player (see DUST).
  /// Puffs are 3D particles (dust.js) kicked back and up from the hooves.
  kickUpDust(view, dt) {
    const { stage } = this;
    const perMetre = (stage.h * stage.ratio) / (2 * Math.tan((stage.camera.fov * Math.PI) / 360));
    stage.dust.update(stage.origin, dt, perMetre);
    if (dt <= 0) return;
    let live = stage.dust.live();
    const meU = stage.camU + CAMERA_BACK;
    const kind = stage.regionAt(meU);
    const pal = stage.track.paletteAt(meU).lin;
    const dust = stage.dustColor(meU);
    const wet = (view.rain ?? 0) > 0.5;
    for (const r of view.riders) {
      if (!r.mounted || r.height > 0 || r.gait < 2 || Math.abs(r.s - meU) > DUST_NEAR) continue;
      const muddy = stage.inMud(r.s, r.x);
      const amount = muddy ? 1.2 : wet ? 0.8 : DUST[kind];
      const anim = this.anim.get(r.id);
      anim.dust = Math.min(2, (anim.dust ?? 0) + dt * DUST_RATE * stage.look.dust * amount * (r.gait === 3 ? 1 : 0.5));
      for (; anim.dust >= 1; anim.dust--) {
        if (live >= DUST_MAX * stage.look.dust) continue;
        live++;
        const splash = wet && !muddy;
        const p = stage.at(r.s - 0.7 - Math.random() * 0.5, r.x + (Math.random() - 0.5) * 0.6, 0.15);
        // Thrown back against the way the road runs, up, and a little aside.
        const back = 1 + Math.random() * 1.5;
        const aside = (Math.random() - 0.5) * 1.2;
        const [vx, vz] = [-Math.sin(p.th) * back + Math.cos(p.th) * aside, Math.cos(p.th) * back + Math.sin(p.th) * aside];
        stage.dust.add(stage.origin, p.x, p.y, p.z, vx, (splash ? 1.6 : 0.8) + Math.random() * 0.6, vz,
          (0.5 + Math.random() * 0.4) * (splash ? 0.6 : 1), splash ? 0.45 : 0.8 + Math.random() * 0.4,
          muddy ? pal.mud : splash ? SPLASH : dust);
      }
    }
  }
}

function gaitForSpeed(speed) {
  return speed > 18 ? 3 : speed > 11 ? 2 : speed > 5 ? 1 : 0;
}
