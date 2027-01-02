// Where the camera stands and what it looks at: behind the rider (the game's own
// view), up high for the broadcast, through a rider's eyes. How it moves, as plain
// sums: camera.js. render.js calls `place` every frame.

import {
  Director, LEAN_RATE, LOOK_RATE, SETTLE_RATE, SIDE_RATE, SPEED_FOV, SPEED_FOV_RATE, bendLean, ease, rideLean, speedWiden,
} from "./camera.js";

const CAMERA_HEIGHT = 5.0; // m above the road
export const CAMERA_BACK = 8.5; // m behind the player
const CAMERA_FOLLOW = 0.8; // how much the camera follows the player sideways
const CAMERA_JUMP_FOLLOW = 0.7; // how much the camera rises with my jump
const CAMERA_SMOOTH = 8; // 1/s, how fast the camera settles to a new height
const LOOK_AHEAD = 7; // m in front of the player the camera looks at
const LOOK_HEIGHT = 1.2; // m above the road there
export const FOV = 52; // degrees, vertical, on landscape screens
const FOV_PORTRAIT = 70;
/// A slingshot widens the view by this many degrees, easing back over this many seconds.
const SLINGSHOT_FOV = 7;
const SLINGSHOT_FOV_TIME = 0.7;
const SHAKE_TIME = 0.35; // s

export class Cameras {
  /// `stage`: the renderer, for its camera and the road.
  constructor(stage) {
    this.stage = stage;
    this.calm = matchMedia("(prefers-reduced-motion: reduce)"); // no roll from your own steering
    this.lookAt = {}; // where the camera looks (reused)
    this.fovKick = 0; // s left of a slingshot's wider view
    this.wide = 0; // 0-1, how much speed widens the view
    this.broadcastFov = null;
    this.lastCamU = null;
    this.clear();
  }

  /// Nothing left of the moment before: we are somewhere else.
  clear() {
    this.shake = 0;
    this.camY = null;
  }

  /// A new size of the screen.
  resize(aspect) {
    this.stage.camera.aspect = aspect;
    this.baseFov = aspect < 1.2 ? FOV_PORTRAIT : FOV;
    this.setFov(this.wantedFov());
  }

  /// Moves the camera on for this frame (`view`: see Renderer.draw). Returns
  /// the road position it stands at, mine, and the floating origin.
  place(view, frameDt) {
    const { me, broadcast } = view;
    this.fovKick = Math.max(0, this.fovKick - frameDt);
    this.wide = ease(this.wide, me.mounted ? speedWiden(me.speed, this.stage.world.topSpeed) : 0, SPEED_FOV_RATE, frameDt);
    if (!broadcast) this.broadcastFov = null;
    const fov = this.wantedFov();
    if (Math.abs(fov - this.stage.camera.fov) > 0.01) this.setFov(fov);
    return broadcast ? this.placeBroadcast(me, frameDt) : this.placeChase(me, frameDt);
  }

  setFov(fov) {
    const { stage } = this;
    stage.camera.fov = fov;
    stage.camera.updateProjectionMatrix();
    this.tanHalf = Math.tan((fov * Math.PI) / 360);
  }

  /// The view's angle now: wider for a moment after a slingshot, and
  /// wider at speed (camera.js).
  wantedFov() {
    if (this.broadcastFov) return this.broadcastFov;
    return this.baseFov + SLINGSHOT_FOV * this.fovKickAmount() + SPEED_FOV * this.wide;
  }

  /// A slingshot: the view widens for a moment.
  slingshotKick() {
    this.fovKick = SLINGSHOT_FOV_TIME;
  }

  /// 0-1, eased: how far the slingshot's wider view is out.
  fovKickAmount() {
    const u = Math.max(0, this.fovKick / SLINGSHOT_FOV_TIME);
    return u * u * (3 - 2 * u);
  }

  shakeCamera() {
    this.shake = SHAKE_TIME;
  }

  /// The camera riding behind and above me (the game's own view): following
  /// me sideways a moment late, leaning into bends (camera.js), a shake when
  /// hit. Returns the road position it stands at, mine, and the floating origin.
  placeChase(me, frameDt) {
    const { stage } = this;
    const { track, camera } = stage;
    // Camera: behind and above me, following me sideways a moment late,
    // leaning into bends (camera.js), a shake when hit.
    const camU = me.s - CAMERA_BACK;
    if (this.lastCamU !== null && Math.abs(camU - this.lastCamU) > 50) this.camY = null; // respawned
    this.goTo(camU);
    // No gait bob: the horse hops with its stride (models.js BOUNCE), the
    // view stays steady (2026-12-21: was up to 7 cm at twice the stride rate,
    // a tremble of the whole view at a gallop).
    this.shake = Math.max(0, this.shake - frameDt);
    const jolt = this.shake / SHAKE_TIME;
    const side = me.x * CAMERA_FOLLOW;
    const steering = this.calm.matches ? 0 : stage.riders.anim.get(me.id)?.turn ?? 0;
    const lean = rideLean(track.curveAt(camU + CAMERA_BACK), me.mounted ? me.speed : 0, steering, stage.world.topSpeed);
    if (this.camY === null) {
      this.camX = side;
      this.lookX = me.x * 0.9;
      this.lean = lean;
    } else {
      this.camX = ease(this.camX, side, SIDE_RATE, frameDt);
      this.lookX = ease(this.lookX, me.x * 0.9, LOOK_RATE, frameDt);
      this.lean = ease(this.lean, lean, LEAN_RATE, frameDt);
    }
    const P = track.place(camU, this.camX, 0, stage.p);
    const origin = { x: P.x, z: P.z };
    const camTarget = track.smoothHeight(camU) + CAMERA_HEIGHT + me.height * CAMERA_JUMP_FOLLOW;
    const meU = camU + CAMERA_BACK;
    const T = track.place(meU + LOOK_AHEAD, this.lookX, 0, this.lookAt);
    const lookTarget = track.smoothHeight(meU + LOOK_AHEAD) + LOOK_HEIGHT + me.height * 0.5;
    const k = 1 - Math.exp(-CAMERA_SMOOTH * frameDt);
    if (this.camY === null) {
      this.camY = camTarget;
      this.lookY = lookTarget;
    } else {
      this.camY += (camTarget - this.camY) * k;
      this.lookY += (lookTarget - this.lookY) * k;
    }
    camera.position.set((Math.random() - 0.5) * 0.4 * jolt, this.camY + (Math.random() - 0.5) * 0.25 * jolt, 0);
    this.aim(T, origin, this.lean);
    return { camU, meU, origin };
  }

  /// The broadcast's camera picked (0-3), or Auto again (null).
  pickCamera(index) {
    this.director ??= new Director();
    this.director.pick(index);
  }

  /// The broadcast camera on now (its name), and whether it cuts by itself.
  get cameraNow() {
    return this.director ? { index: this.director.index, auto: this.director.auto } : null;
  }

  /// The broadcast (airace.fun, M30 E3): one of three cameras up high over the
  /// rider followed (the leader), or their eyes (M32 D), cutting between them on Auto and zooming
  /// slowly in and out (camera.js Director). Between cuts it drifts after the
  /// leader; a cut jumps.
  placeBroadcast(me, frameDt) {
    const { stage } = this;
    const { track, camera } = stage;
    this.director ??= new Director();
    const shot = this.director.shot(performance.now() / 1000, me);
    this.eyesOf = shot.eyes ? me.id : null;
    this.broadcastFov = (shot.fov * this.baseFov) / FOV; // wider on an upright screen, as the game's view
    if (Math.abs(this.broadcastFov - camera.fov) > 0.01) this.setFov(this.broadcastFov);
    if (shot.eyes) return this.placeEyes(me, shot, frameDt);
    const jump = shot.cut || !this.tv || Math.abs(me.s - this.tv.s) > 50; // a cut, or a new leader far off
    if (jump) this.tv = { s: me.s, x: me.x, back: shot.back, side: shot.side, up: shot.up, ahead: shot.ahead };
    else {
      const tv = this.tv;
      tv.s = me.s;
      tv.x = ease(tv.x, me.x, SIDE_RATE, frameDt);
      for (const k of ["back", "side", "up", "ahead"]) tv[k] = ease(tv[k], shot[k], SETTLE_RATE, frameDt);
    }
    const tv = this.tv;
    const camU = me.s - tv.back;
    this.goTo(camU);
    const across = tv.x * 0.5 + tv.side;
    const P = track.place(camU, across, 0, stage.p);
    const origin = { x: P.x, z: P.z };
    // Over the land beside the road the height counts from the ground there.
    const rounded = track.smoothHeight(camU) - P.y;
    this.camY = Math.max(P.y, track.groundAt(camU, across)) + rounded + tv.up;
    const T = track.place(me.s + tv.ahead, tv.x * 0.7, 0, this.lookAt);
    this.lookY = track.smoothHeight(me.s + tv.ahead) + LOOK_HEIGHT;
    camera.position.set(0, this.camY, 0);
    this.aim(T, origin);
    return { camU, meU: me.s, origin };
  }

  /// Through the rider's eyes (M32 D): from the saddle along the road, over
  /// the horse's head (the rider isn't drawn: drawRiders). It goes where the
  /// horse goes, jumps and ramps too, but doesn't hop with the stride.
  placeEyes(me, shot, frameDt) {
    const { stage } = this;
    const { track, camera } = stage;
    const camU = me.s - shot.back;
    this.tv = null; // the next camera starts afresh
    this.goTo(camU);
    const lift = me.height > 0 ? me.height : stage.rampLift(me.s, me.x);
    const lean = bendLean(track.curveAt(me.s), me.speed);
    // The head goes where the leaning horse takes it (M41 A).
    const tilt = stage.riders.leanOf(me.id);
    const x = me.x + Math.sin(tilt) * shot.up;
    this.lean = shot.cut ? lean : ease(this.lean ?? lean, lean, LEAN_RATE, frameDt);
    const P = track.place(camU, x, 0, stage.p);
    const origin = { x: P.x, z: P.z };
    this.camY = track.smoothHeight(camU) + shot.up * Math.cos(tilt) + lift;
    const T = track.place(me.s + shot.ahead, x, 0, this.lookAt);
    this.lookY = track.smoothHeight(me.s + shot.ahead) + LOOK_HEIGHT + lift * 0.5;
    camera.position.set(0, this.camY, 0);
    this.aim(T, origin, this.lean);
    return { camU, meU: me.s, origin };
  }

  /// The camera's road position is now camU: the road near it is laid out
  /// (afresh after a jump far away).
  goTo(camU) {
    const { stage } = this;
    this.lastCamU = camU;
    stage.track.focus(camU);
    stage.track.road.keepNear(camU);
    stage.gatherNear(camU);
  }

  /// Turns the camera, where it stands, to road place T at the height lookY,
  /// rolled right by `lean` (turning about the view clockwise).
  aim(T, origin, lean = 0) {
    const { camera } = this.stage;
    camera.lookAt(T.x - origin.x, this.lookY, T.z - origin.z);
    if (lean) camera.rotateZ(-lean);
    camera.updateMatrixWorld();
  }
}
