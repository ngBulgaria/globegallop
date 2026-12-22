// 3D renderer (three.js, WebGL). The road is a real 3D path built from the
// world's curvature and heights (track.js); static geometry comes in cached
// 100 m chunks (chunks.js); the sky, mountains and lights follow the camera
// (sky.js); horses and riders are skinned low-poly models (models.js); flat
// things like names and "+points" text go on a 2D overlay (overlay.js).
//
// The camera rides behind and above the player, looking down at the road
// ahead. Positions are rebased on the camera every frame (floating origin),
// so float precision is the same anywhere on the 20 km loop.

import * as THREE from "../vendor/three/three.module.js";
import { DESERT, FOREST, SNOW, Track, WATER_DOWN, hash, mix } from "./track.js";
import { BUILD_NOW, Chunks, shadeFoot, startChunkWorker } from "./chunks.js";
import { Dust } from "./dust.js";
import { Downfall } from "./downfall.js";
import { Birds, dropLife, lifeMaterials, lifeMeshes, smokeScale } from "./life.js";
import { IN_MUD, IN_SAND, IN_SNOW, Prints } from "./prints.js";
import { Auras, BUBBLE_UP, burst, explode, trail } from "./effects.js";
import { Glow } from "./glow.js";
import { BillboardArt } from "./billboards.js";
import { MeshBuilder, OBJECTS, RAMP } from "./scenery.js";
import { SHADOW_DIR, SHADOW_REACH, SUN, Sky, clouded, installAir, setDefine } from "./sky.js";
import { FOG_NEAR, Weather, weather } from "./weather.js";
import { FX_SHIELD, FX_SLINGSHOT, FX_STUMBLE, FX_THUNDER, FX_THUNDER_KICK, FX_WIND, Overlay, WAKE } from "./overlay.js";
import {
  Parts, buildModels, createCow, createHorse, createPerson, lookFor, paint, poseCow, poseHorse, posePerson, rim,
  posedOnFrame, setDetail,
  hoofAt, landings, material as bodies,
} from "./models.js";
import { AutoQuality, ratiosFor } from "./quality.js";
import {
  LOOKS, SHADOWS_ALL, SHADOWS_RIDERS, ladder, looksToReady, simplerFrom, snapToTexels, startLevel,
} from "./graphics.js";
import {
  Director, LEAN_RATE, SETTLE_RATE, SIDE_RATE, SPEED_FOV, SPEED_FOV_RATE, bendLean, ease, speedWiden,
} from "./camera.js";
import {
  WIND_CALM, WIND_RAIN, swaying, tuftGeometry, tuftMaterial, tuftMesh, waterMaterial, wetted, wind,
} from "./nature.js";

const DRAW_BEHIND = 40; // m behind the camera
const DRAW_BEHIND_BROADCAST = 110; // m: from up high the pack behind the leader is in view
const SHOW_FROM = 500; // m of road ahead built before a new world is shown to somebody riding
const CAMERA_HEIGHT = 5.0; // m above the road
const CAMERA_BACK = 8.5; // m behind the player
const CAMERA_FOLLOW = 0.8; // how much the camera follows the player sideways
const CAMERA_JUMP_FOLLOW = 0.7; // how much the camera rises with my jump
const CAMERA_SMOOTH = 8; // 1/s, how fast the camera settles to a new height
const LOOK_AHEAD = 7; // m in front of the player the camera looks at
const LOOK_HEIGHT = 1.2; // m above the road there
const FOV = 52; // degrees, vertical, on landscape screens
const FOV_PORTRAIT = 70;
/// A slingshot widens the view by this many degrees, easing back over this many seconds.
const SLINGSHOT_FOV = 7;
const SLINGSHOT_FOV_TIME = 0.7;
/// Hint at the wake of a rider up to this far ahead (metres), even out of it.
const WAKE_HINT = 15;
// Tone mapping (M24 A): "Neutral" keeps the palettes' colours and rolls off
// the brightest ones instead of clipping them to white; a little more
// exposure makes up for the touch of contrast it adds in the dark.
const EXPOSURE = 1.08;
const MAX_PIXEL_RATIO = 2;
const MAX_PIXEL_RATIO_TOUCH = 1.5; // phones: fewer pixels, steadier frame rate
const SHAKE_TIME = 0.35; // s
const WIND_CHANGE = 0.5; // 1/s: how fast the wind rises with rain (and calms after)
const STRIDE_BY_GAIT = [1.6, 2.2, 2.8, 3.4]; // m per gait cycle
const RUN_STRIDE = 1.3; // m per running stride on foot
const HORSE_REAR_TIME = 1.0; // s, a horse rears after losing its rider
const TUMBLE_SPIN = 9; // rad/s while a thrown rider tumbles
const ORB_HEIGHT = 1.3; // m above the road
const ORB_RADIUS = 0.35; // m
const VINE_FADE = 3; // s, a vine fades out over its last seconds
const TREE_LEAN = 0.09; // rad: trees that will fall lean toward the road
const TREE_DRAW = 700; // m ahead (and 60 m behind) standing hazard trees are drawn
const BOULDER_DROP = 11; // m, boulders of a rockfall start this high
const BOULDER_FROM = 9; // m beyond the road edge, on the site's side
// Entity kinds and phases, as Game.entities() gives them.
const ENTITY_TREE = 1;
const ENTITY_BOULDER = 2;
const ENTITY_ROCKET = 3;
const ENTITY_STAMPEDE = 4;
// Herds of cattle (M23): only drawn once they charge, out of nowhere (user,
// 2026-12-12); rows along the road and the room each head takes across;
// how long they take to swing onto the road, from how far beside it.
const HERD_ROWS = 5;
const HERD_ROW_GAP = 3.3;
const HERD_COL_GAP = 2.1;
const HERD_ENTER = 1.2;
const HERD_FROM = 14;
const PHASE_GONE = 2;
/// Fire Rocket flight speed (m/s), as `ROCKET_SPEED` in shared/src/tuning.rs:
/// rockets are moved on by it between the 20 Hz updates.
const ROCKET_SPEED = 60;
const ROCKET_UP = 1.6; // m above the road
const SMOKE_EVERY = 0.03; // s between trail puffs
const PHASE_FALLING = 0;
const PHASE_DOWN = 1;
const MAX_SHADOWS = 256;
// A horse's shadow (M24 C): a soft one under it, nudged away from the sun,
// and a longer, fainter one cast away from the sun, reaching farther the
// higher it jumps.
const SHADOW_NUDGE = 0.3; // m
// Real sun shadows (M26 B; who casts them by graphics level): the shadow
// map's middle lies this share of its range ahead of the player; the sun
// light sits SUN_BACK m up its rays from there; how dark the shade is
// (1: no sun at all); soft edges this many texels wide; biases against
// stripes ("acne") on surfaces facing the sun.
const SHADOW_AHEAD = 0.5;
const SUN_BACK = 150;
const SHADE = 0.75;
const SHADOW_SOFT = 2.5;
const SHADOW_BIAS = -0.0004;
const SHADOW_NORMAL_BIAS = 0.04;
const BLOB_DARK = 0.45; // the soft blobs under riders and orbs, in fair weather...
const SCENERY_BLOB_DARK = 0.3; // ...and those under scenery
// The blob a horse casts away from the sun where no real shadow falls: its
// middle and half its length this many metres per SHADOW_REACH (how far
// shadows reach per metre of height) away from the horse.
const CAST_FROM = 0.75;
const CAST_LENGTH = 0.7;
const RIM = 0.3; // strength of the rim light round riders (models.js rim), by the sky's colour
// Hoof dust (M24 C) from horses at a canter or gallop near the camera: how
// much by region kind (as PALETTES; 0: a paved road raises none), coloured
// like the road (snow: like snow); splashes in rain, spatters in mud.
const DUST = [1, 1.3, 1.1, 0.6, 0, 0.3, 1];
const DUST_NEAR = 40; // m from the player
const PRINTS_TO = 45; // m ahead of the camera horses leave prints (prints.js)
const DUST_RATE = 16; // puffs a second at a gallop (half at a canter)
const DUST_MAX = 300; // puffs alive when hooves raise no more (dust.js has DUST_SLOTS)
const HERD_DUST_EVERY = 0.06; // s between the puffs a running herd raises, up to HERD_DUST_NEAR m away
const HERD_DUST_NEAR = 160;
const SPLASH = [0.55, 0.63, 0.73]; // linear
const NAME_FULL = 40; // m: name tags are fully visible up to here
const NAME_GONE = 70; // m: and faded out here
const GATHER_EVERY = 5; // m the camera moves before the ramps, sites, herds and mud near it are looked up again
const COARSE_POINTER = matchMedia("(pointer: coarse)");

export class Renderer {
  /// world: { segLen, halfWidth, rumbleWidth, kickWindup, kickDuration,
  ///          kickZone, topSpeed, hazardNumbers ([fall, down, re-arm, tree
  ///          length, deck]), stampedeNumbers ([speed, depth, run, leave,
  ///          re-arm]), road (RoadData: the static world near you) }
  /// options: { antialias (edge smoothing, MSAA; can't change later),
  /// worker (build the world in the chunk worker, M25 D2) }
  constructor(canvas, world, { antialias = true, worker = true } = {}) {
    this.canvas = canvas;
    this.chunkWorker = worker ? startChunkWorker() : null;
    this.stale = true; // the canvas was cleared (a new size): draw now, whatever else
    installAir(); // our fog, before any material is compiled
    this.gl = new THREE.WebGLRenderer({ canvas, antialias, powerPreference: "high-performance" });
    this.gl.toneMapping = THREE.NeutralToneMapping;
    this.gl.toneMappingExposure = EXPOSURE;
    this.scene = new THREE.Scene();
    this.graphics = "auto"; // the Graphics setting (graphics.js); settings set it
    this.look = LOOKS[startLevel(this.graphics, COARSE_POINTER.matches)];
    this.scene.fog = new THREE.Fog(0xffffff, FOG_NEAR, this.look.drawAhead); // it ends where the road drawn does
    this.weather = new Weather(); // the rain's mood (M39 C)
    this.camera = new THREE.PerspectiveCamera(FOV, 1, 0.3, 2600);
    this.camera.rotation.order = "YXZ";
    this.sky = new Sky(this.scene);
    // Real sun shadows (M26 B): the sun light casts them on Medium and High.
    this.gl.shadowMap.enabled = true;
    this.gl.shadowMap.type = THREE.PCFShadowMap;
    const sun = this.sky.sun;
    this.scene.add(sun.target);
    Object.assign(sun.shadow, { bias: SHADOW_BIAS, normalBias: SHADOW_NORMAL_BIAS, radius: SHADOW_SOFT, intensity: SHADE });
    Object.assign(sun.shadow.camera, { near: 1, far: SUN_BACK * 2 });
    // The shadow camera's sideways and up axes (it looks down the sun's rays).
    this.sunU = new THREE.Vector3().crossVectors(new THREE.Vector3(0, 1, 0), SUN).normalize();
    this.sunV = new THREE.Vector3().crossVectors(SUN, this.sunU);
    // What the boards beside the road show (M16 C); hud.js switches it to
    // your milestone.
    this.billboards = new BillboardArt(Math.min(8, this.gl.capabilities.getMaxAnisotropy()));
    this.materials = makeMaterials(this.gl, this.billboards.texture);
    // The clouds' shadows fall on the land, what stands on it and who rides
    // there (M26 C; by graphics level).
    const m = this.materials;
    this.clouded = [m.terrain, m.road, m.decal, m.water, m.scenery, m.tufts, m.life.sails, m.life.flags, bodies];
    for (const material of this.clouded) clouded(material);
    // What mirrors the sky or the sun, by graphics level: the wet road and
    // rivers (M39 C), coats, helmets and leather (M39 E).
    this.mirrors = [m.road, m.water, bodies];
    this.statics = new THREE.Group();
    this.scene.add(this.statics);
    this.overlay = new Overlay(canvas);
    this.dust = new Dust(this.scene); // hoof dust, smoke and fire, 3D (M26 E, M39 D)
    this.downfall = new Downfall(this.scene); // rain, snow and leaves (M39 D)
    this.auras = new Auras(this.scene); // bubbles and bolts round riders (M39 D)
    this.prints = new Prints(this.scene); // of hooves, in snow, sand and mud (M39 E)
    this.birds = new Birds(this.scene, m.life.birds);
    this.glow = new Glow(); // bloom and vignette on High (M26 F)

    // Soft round shadows under riders and orbs, one draw call for all.
    const blob = new THREE.MeshBasicMaterial({
      color: 0x000000, map: this.materials.shadow.map, transparent: true, opacity: BLOB_DARK, depthWrite: false,
      polygonOffset: true, polygonOffsetFactor: -4, polygonOffsetUnits: -4,
    });
    this.blobs = new THREE.InstancedMesh(new THREE.PlaneGeometry(2, 2).rotateX(-Math.PI / 2), blob, MAX_SHADOWS);
    this.blobs.frustumCulled = false;
    this.blobs.renderOrder = 1;
    this.scene.add(this.blobs);

    this.orbGeometry = new THREE.IcosahedronGeometry(ORB_RADIUS, 2);
    this.orbMaterial = new THREE.MeshBasicMaterial({ color: 0xb48cff });
    this.glowMaterial = new THREE.SpriteMaterial({
      map: glowTexture(), color: 0xc9a4ff, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending,
    });
    this.orbs = [];
    this.vineGeometry = vineGeometry();
    this.vines = [];
    this.trees = new Map(); // hazard site id -> tree mesh
    this.boulders = new Map(); // entity id -> boulder mesh
    this.herds = new Map(); // herd id -> { cows, lastS, at, dustAt }

    this.meshes = new Map(); // rider id -> { key, horse, person }
    this.m = new THREE.Matrix4();
    this.q = new THREE.Quaternion();
    this.e = new THREE.Euler(0, 0, 0, "YXZ");
    this.v = new THREE.Vector3();
    this.sc = new THREE.Vector3();
    this.p = {};
    this.lookAt = {}; // where the camera looks (reused)
    this.projected = {}; // project's road point (reused)
    this.items = []; // what the overlay draws this frame, far to near
    this.itemPool = []; // their objects, reused frame after frame
    this.frameNo = 0; // counts frames: meshes and animations not seen this frame go
    this.quality = new AutoQuality(); // how sharp, by how fast frames are
    this.setWorld(world);
    this.resize();
    this.warmUp();
    addEventListener("resize", () => this.resize());
  }

  /// Readies what first shows up in the middle of a ride (a vine, a Fire
  /// Rocket, a shield; rain and snow are always in the scene): the browser
  /// prepares a material when it is first drawn, which would hold up that
  /// frame. They stay in the scene, hidden, so `compile` finds them for other
  /// levels too. The horses' shapes, the river and the grass tufts too.
  warmUp() {
    buildModels();
    const vine = this.addVine();
    const rocket = rocketMesh().mesh;
    this.scene.add(rocket);
    this.auras.warmUp();
    this.compile([this.look]);
    vine.visible = false;
    rocket.visible = false;
  }

  /// Has the browser build the shaders of everything in the scene (and of a
  /// river, grass tufts, sails, a flag and smoke, which may not be) as each of `looks` needs them;
  /// three.js keeps them. The look stays as it was.
  compile(looks) {
    const water = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), this.materials.water);
    water.geometry.setAttribute("waterAt", new THREE.Float32BufferAttribute(new Float32Array(8), 2));
    const tufts = tuftMesh(tuftGeometry(), this.materials.tufts, [{ x: 0, y: 0, z: 0, yaw: 0, size: 1,
      color: [1, 1, 1], bloom: [1, 1, 1] }]);
    const at = { x: 0, y: 0, z: 0, yaw: 0, size: 1, color: [1, 1, 1] };
    const notes = ["sails", "flags", "smoke"].map((kind) => ({ kind, ...at }));
    const life = lifeMeshes(this.chunks.lifeShapes, this.materials.life, notes);
    this.scene.add(water, tufts, ...Object.values(life));
    for (const look of looks) {
      this.setShaders(look);
      this.gl.compile(this.scene, this.camera);
    }
    this.setShaders(this.look);
    this.scene.remove(water, tufts, ...Object.values(life));
    dropLife(life);
    water.geometry.dispose();
    tufts.geometry.dispose();
    tufts.dispose();
  }

  /// Has every material use the shaders `look` needs (graphics.js shadersDiffer).
  setShaders(look) {
    setDefine(this.clouded, "USE_CLOUDS", look.clouds);
    setDefine(this.mirrors, "USE_MIRROR", look.mirror);
    this.sky.sun.castShadow = look.shadows > 0;
  }

  /// Readies the shaders of the level drawn (one chosen in the settings has
  /// others than the constructor's) and of those automatic quality may step
  /// to, once for each Graphics setting, while the picture is still covered and the
  /// world is there: built at the step itself they froze the ride (M33 D).
  readySteps() {
    if (this.readied === this.graphics) return;
    this.readied = this.graphics;
    this.compile([this.look, ...looksToReady(this.look, this.steps)]);
  }

  /// Switches to another world (e.g. the server's after connecting).
  setWorld(world) {
    this.chunks?.dispose();
    for (const mesh of [...(this.trees?.values() ?? []), ...(this.boulders?.values() ?? [])]) {
      this.scene.remove(mesh);
      mesh.geometry.dispose();
    }
    this.trees?.clear();
    this.boulders?.clear();
    for (const herd of this.herds?.values() ?? []) this.removeHerd(herd);
    this.herds?.clear();
    // Covered until it is built (see `uncover`), not popping up bit by bit.
    this.cover(false);
    this.world = world;
    this.track = new Track(world);
    [this.fallTime, this.downTime, this.rearmTime, this.treeLength] = world.hazardNumbers ?? [1.4, 12, 25, 10];
    [this.herdSpeed, , this.herdRun, this.herdLeave, this.herdRearm] = world.stampedeNumbers ?? [10, 18, 25, 2, 30];
    this.chunks = new Chunks(this.track, world, this.materials, this.statics, this.chunkWorker);
    this.chunks.showTufts = this.look.tufts;
    this.chunks.castShadows = this.look.shadows >= SHADOWS_ALL;
    this.ramps = [];
    this.sites = [];
    this.herdSpots = [];
    this.lastCamU = null;
    this.gatheredAt = null;
    this.clearMoment();
  }

  /// Nothing left of the moment before: we are somewhere else.
  clearMoment() {
    // Rockets still flying just go: no explosion there.
    for (const { mesh } of this.rockets?.values() ?? []) this.scene.remove(mesh);
    this.rockets?.clear();
    this.anim = new Map(); // rider id -> animation state
    this.overlay.particles = [];
    this.dust.clear();
    this.prints.clear();
    this.shake = 0;
    this.camY = null;
  }

  /// A past race watched again jumps to another moment (replay.js).
  cutAway() {
    this.clearMoment();
    this.director?.jump();
  }

  /// Hides the picture at once while what is near is built (`jump`: we
  /// jumped to a spot with nothing built, M25 D1; else a new world).
  cover(jump) {
    this.covered = true;
    this.jumped = jump;
    this.canvas.classList.remove("ready");
  }

  /// Fades the picture in once everything is there as far as `built` m
  /// ahead: for a new world the whole view behind the menu, the closer part
  /// on a ride; after a jump what would otherwise be built at once.
  uncover(built, playing) {
    const needed = this.jumped ? BUILD_NOW : playing ? SHOW_FROM : this.look.drawAhead;
    if (!this.covered || built < needed) return;
    this.readySteps();
    this.covered = false;
    this.canvas.classList.add("ready");
  }

  resize() {
    const w = innerWidth;
    const h = innerHeight;
    this.w = w;
    this.h = h;
    const touch = COARSE_POINTER.matches;
    const full = Math.min(devicePixelRatio || 1, touch ? MAX_PIXEL_RATIO_TOUCH : MAX_PIXEL_RATIO);
    const ratios = ratiosFor(full);
    // Automatic quality's step: a graphics level and a sharpness (graphics.js).
    const steps = (this.steps = ladder(this.graphics, touch, ratios.length));
    this.quality.setLevels(steps.length);
    const step = steps[this.quality.level];
    this.setLook(LOOKS[step.level]);
    this.glowing = this.look.glow && step.glow;
    const ratio = ratios[step.ratio];
    this.ratio = ratio;
    this.gl.setPixelRatio(ratio);
    this.gl.setSize(w, h, false);
    this.camera.aspect = w / h;
    this.baseFov = w / h < 1.2 ? FOV_PORTRAIT : FOV;
    this.setFov(this.wantedFov());
    // Names and points stay readable, however blurry the world behind them.
    this.overlay.resize(w, h, Math.min(full, Math.max(1, ratio)));
    this.stale = true;
  }

  /// The Graphics setting (graphics.js GRAPHICS) changed or was loaded:
  /// automatic quality starts over from that setting's best step.
  setGraphics(setting) {
    if (setting === this.graphics) return;
    this.graphics = setting;
    this.quality.restart();
    this.resize();
    if (!this.covered) this.readySteps();
  }

  /// Draws what graphics level `look` (graphics.js LOOKS) draws.
  setLook(look) {
    if (look === this.look && this.lookApplied) return;
    this.look = look;
    this.lookApplied = true; // the constructor picks a look before it can apply it
    this.chunks.showTufts = look.tufts;
    this.chunks.showLife = look.life;
    this.chunks.castShadows = look.shadows >= SHADOWS_ALL;
    this.setShaders(look); // built before the ride (`readySteps`)
    if (!look.shadows) return;
    const shadow = this.sky.sun.shadow;
    if (shadow.mapSize.x !== look.shadowMap) {
      shadow.map?.dispose();
      shadow.map = null;
      shadow.mapSize.set(look.shadowMap, look.shadowMap);
    }
    Object.assign(shadow.camera, { left: -look.shadowRange, right: look.shadowRange, top: look.shadowRange,
      bottom: -look.shadowRange });
    shadow.camera.updateProjectionMatrix();
  }

  /// Puts the sun light (and so its shadow map) over the road ahead of the
  /// player at `meU`, moved in whole texels (graphics.js snapToTexels).
  placeSun(meU) {
    const sun = this.sky.sun;
    const range = this.look.shadowRange;
    const at = this.track.place(meU + range * SHADOW_AHEAD, 0, 0, {});
    if (this.look.shadows) snapToTexels(at, this.sunU, this.sunV, (2 * range) / this.look.shadowMap);
    sun.target.position.set(at.x - this.origin.x, at.y, at.z - this.origin.z);
    sun.position.copy(sun.target.position).addScaledVector(SUN, SUN_BACK);
    sun.target.updateMatrixWorld();
    this.shadowMiddle = meU + range * SHADOW_AHEAD;
  }

  /// Does a real shadow fall from what stands at road position s (Medium and
  /// High: inside the shadow map, with a margin for its edge)?
  inShadowMap(s) {
    return this.look.shadows > 0 && Math.abs(s - this.shadowMiddle) < this.look.shadowRange * 0.8;
  }

  /// A frame of a ride took `ms`: draws with fewer or more pixels from now
  /// on if that calls for it (quality.js).
  paced(ms) {
    if (!this.covered && this.quality.frame(ms)) this.resize();
  }

  setFov(fov) {
    this.camera.fov = fov;
    this.camera.updateProjectionMatrix();
    this.tanHalf = Math.tan((fov * Math.PI) / 360);
  }

  /// The view's angle now: wider for a moment after a slingshot, and
  /// wider at speed (camera.js).
  wantedFov() {
    if (this.broadcastFov) return this.broadcastFov;
    return this.baseFov + SLINGSHOT_FOV * this.fovKickAmount() + SPEED_FOV * (this.wide ?? 0);
  }

  /// A slingshot: the view widens for a moment.
  slingshotKick() {
    this.fovKick = SLINGSHOT_FOV_TIME;
  }

  /// 0-1, eased: how far the slingshot's wider view is out.
  fovKickAmount() {
    const u = Math.max(0, (this.fovKick ?? 0) / SLINGSHOT_FOV_TIME);
    return u * u * (3 - 2 * u);
  }

  /// The mounted rider on the ground ahead whose wake we ride in (the
  /// strongest, as the sim judges it, from what we draw), or failing that the
  /// nearest one a little ahead in about our line, as a hint where to go.
  wakeLeader(view) {
    const me = view.me;
    if (!me.mounted || me.height > 0) return null;
    let best = null;
    let bestStrength = 0;
    let hint = null;
    let hintDs = WAKE_HINT;
    for (const r of view.riders) {
      if (r.id === me.id || !r.mounted || r.height > 0) continue;
      const ds = r.s - me.s;
      const dx = Math.abs(r.x - me.x);
      if (ds <= WAKE.near || ds > WAKE_HINT) continue;
      const along = ds >= WAKE.max ? 0 : ds < WAKE.fullFrom ? (ds - WAKE.near) / (WAKE.fullFrom - WAKE.near)
        : ds <= WAKE.fullTo ? 1 : (WAKE.max - ds) / (WAKE.max - WAKE.fullTo);
      const side = dx <= WAKE.core ? 1 : dx >= WAKE.halfWidth ? 0 : (WAKE.halfWidth - dx) / (WAKE.halfWidth - WAKE.core);
      if (along * side > bestStrength) {
        bestStrength = along * side;
        best = r;
      }
      if (dx < 4 && ds < hintDs) {
        hintDs = ds;
        hint = r;
      }
    }
    return best ?? hint;
  }

  /// A dust puff at a rider's position (hits, falls, trampling).
  puff(rider, big = true, size = big ? 1.6 : 1) {
    if (rider && this.origin) this.groundPuff(rider.s, rider.x, size, big ? 0.7 : 0.45);
  }

  /// Puffs going out along the ground at s, x (effects.js burst), in the
  /// ground's colour; splashes on a wet road. `n`: how many (Low: fewer).
  groundPuff(s, x, size, life, n = 9) {
    const wet = this.weather.wet > 0.5;
    burst(this.dust, this.origin, this.at(s, x, 0), size, life, wet ? SPLASH : this.dustColor(s),
      { wet, n: Math.ceil(n * this.look.dust) });
  }

  /// The colour of the dust at road position s (linear).
  dustColor(s) {
    const pal = this.track.paletteAt(s).lin;
    return this.regionAt(s) === SNOW ? pal.snow : mix(pal.road, [1, 1, 1], 0.25);
  }

  /// The kind of region at road position s (as PALETTES).
  regionAt(s) {
    const { a, b, u } = this.track.regionMix(s);
    return u < 0.5 ? a : b;
  }

  /// Is (s, x) in mud?
  inMud(s, x) {
    return this.mud.some((o) => s >= o.s && s <= o.s + o.len && x >= o.xMin && x <= o.xMax);
  }

  /// The prints of the hooves of rider `r` that came down since the last
  /// frame (`a`: its animation), where the ground is soft (prints.js).
  pressPrints(r, a) {
    const before = a.printed ?? a.phase;
    a.printed = a.phase;
    if (!this.look.prints || r.height > 0 || r.s < this.camU - 2 || r.s > this.camU + PRINTS_TO) return;
    for (const leg of landings(r.gait, before, a.phase)) {
      const [ahead, aside] = hoofAt(r.gait, leg);
      const [s, x] = [r.s + ahead, r.x + aside];
      const region = this.regionAt(s);
      const kind = this.inMud(s, x) ? IN_MUD : region === SNOW ? IN_SNOW : region === DESERT ? IN_SAND : null;
      if (kind === null || this.track.riverAt(s) || this.rampLift(s, x)) continue;
      const p = this.at(s, x, 0);
      const slope = this.track.smoothSlope(s);
      const flat = 1 / Math.hypot(1, slope);
      const th = p.th - a.yaw;
      this.prints.add(this.origin, p.x, p.y, p.z, [Math.sin(th) * flat, slope * flat, -Math.cos(th) * flat], kind);
    }
  }

  /// A white impact ring where a kick or a landing hit.
  flash(rider) {
    if (rider) this.overlay.add({ type: "flash", s: rider.s, x: rider.x, life: 0.25 });
  }

  /// Text rising from a rider, e.g. "+162". `mine` makes it big and gold.
  popup(rider, text, mine) {
    if (rider) this.overlay.add({ type: "popup", s: rider.s, x: rider.x, life: 1.4, text, mine });
  }

  /// Holds the current picture for `ms` milliseconds (hit-stop).
  hitStop(ms) {
    this.frozenUntil = performance.now() + ms;
  }

  shakeCamera() {
    this.shake = SHAKE_TIME;
  }

  /// view: { me (rider), riders (all, including me), bounty ({ id, value }
  /// of the rider in view most worth unseating, or null), wake (0-1, how
  /// strongly a slipstream tows me), boosted (bool), orbs ([{ s, x }] that
  /// are there), entities ([{ kind, s, x, ttl }]), nameOf (id -> display
  /// name), isBot (id -> bool: bots ride in grey), watching (me is a rider we
  /// follow, not the player: no player outfit), playing (false: behind the
  /// menu) }, interpolated.
  /// frameDt: seconds since the last frame (0 while paused).
  draw(view, frameDt) {
    // Hit-stop: keep the last picture on screen for a moment.
    if (performance.now() < (this.frozenUntil ?? 0) && !this.stale) return;
    this.stale = false;
    const { track, camera } = this;
    const me = view.me;
    this.myId = me.id;
    this.playerId = view.watching ? null : me.id;
    this.bounty = view.bounty;
    this.frameNo++;
    this.animate(view.riders, frameDt);
    const now = performance.now() / 1000;
    this.fovKick = Math.max(0, (this.fovKick ?? 0) - frameDt);
    this.wide = ease(this.wide ?? 0, me.mounted ? speedWiden(me.speed, this.world.topSpeed) : 0, SPEED_FOV_RATE, frameDt);
    if (!view.broadcast) this.broadcastFov = null;
    const fov = this.wantedFov();
    if (Math.abs(fov - camera.fov) > 0.01) this.setFov(fov);

    const { camU, meU, origin } = view.broadcast ? this.placeBroadcast(me, frameDt) : this.placeChase(me, frameDt);
    this.origin = origin;
    this.camU = camU;

    // A jump to where nothing is built (a respawn far away, someone else
    // to watch): covered for a moment while the near chunks are built over a
    // few frames, not all in one.
    if (!this.covered && this.chunks.missing(camU)) this.cover(true);
    const behind = view.broadcast ? DRAW_BEHIND_BROADCAST : DRAW_BEHIND;
    // By the view without what speed widens it, or chunks would change shape and back.
    const angle = view.broadcast ? this.broadcastFov : this.baseFov;
    this.chunks.simplerFrom = simplerFrom(this.h * this.ratio, Math.tan((angle * Math.PI) / 360));
    const built = this.chunks.update(camU, behind, this.look.drawAhead, origin, this.covered);
    this.setMood(view.rain ?? 0, frameDt);
    this.uncover(built, view.playing);
    const pal = track.paletteAt(meU);
    this.sky.update(0, this.camY, 0, 0, track.lowest, pal, this.scene.fog, track.treesAt(meU), this.weather.rain);
    this.sky.drift(frameDt);
    this.placeSun(meU);
    this.sky.moveCloudShadows(origin, frameDt);
    rim.color.value.copy(weather.skyHorizon.value).multiplyScalar(RIM);
    // The wind: plants, tufts and rivers move on; it blows harder in rain.
    wind.time.value += frameDt;
    const gale = WIND_CALM + (WIND_RAIN - WIND_CALM) * (view.rain ?? 0);
    wind.strength.value += (gale - wind.strength.value) * Math.min(1, frameDt * WIND_CHANGE);

    this.birds.update(camU, this.look.life, (s, x, up) => this.at(s, x, up), (s) => this.regionAt(s));

    this.blobCount = 0;
    this.prints.update(origin, frameDt);
    this.drawRiders(view, now);
    this.kickUpDust(view, frameDt);
    this.dropDown(meU, frameDt);
    this.drawOrbs(view.orbs ?? [], now);
    this.drawVines(view.entities ?? []);
    this.drawHazards(view.entities ?? []);
    this.drawStampedes(view.entities ?? [], now);
    this.drawRockets(view.entities ?? [], now);
    this.blobs.count = this.blobCount;
    this.blobs.instanceMatrix.needsUpdate = true;

    this.gl.render(this.scene, camera);
    if (this.glowing) this.glow.apply(this.gl);
    this.drawOverlay(view, frameDt, now);
  }

  /// What `rain` (0-1, where I am) does to the light, the fog and the shadows
  /// (weather.js; the sky's colours: Sky.update).
  setMood(rain, frameDt) {
    const mood = this.weather.step(rain, frameDt, this.covered);
    const { fog } = this.scene;
    fog.near = mood.fogNear;
    fog.far = this.look.drawAhead * mood.fogFar;
    const { shadow } = this.sky.sun;
    shadow.intensity = SHADE * mood.shade;
    shadow.radius = SHADOW_SOFT * mood.soft;
    this.blobs.material.opacity = BLOB_DARK * (0.5 + 0.5 * mood.shade); // under a horse it stays darker
    this.materials.shadow.opacity = SCENERY_BLOB_DARK * mood.shade;
  }

  /// The camera riding behind and above me (the game's own view): following
  /// me sideways a moment late, leaning into bends (camera.js), a shake when
  /// hit. Returns the road position it stands at, mine, and the floating origin.
  placeChase(me, frameDt) {
    const { track, camera } = this;
    // Camera: behind and above me, following me sideways a moment late,
    // leaning into bends (camera.js), a shake when hit.
    const camU = me.s - CAMERA_BACK;
    if (this.lastCamU !== null && Math.abs(camU - this.lastCamU) > 50) this.camY = null; // respawned
    this.lastCamU = camU;
    // The road near the camera (laid out afresh after a jump far away).
    track.focus(camU);
    track.road.keepNear(camU);
    this.gatherNear(camU);
    // No gait bob: the horse hops with its stride (models.js BOUNCE), the
    // view stays steady (2026-12-21: was up to 7 cm at twice the stride rate,
    // a tremble of the whole view at a gallop).
    this.shake = Math.max(0, this.shake - frameDt);
    const jolt = this.shake / SHAKE_TIME;
    const side = me.x * CAMERA_FOLLOW;
    const lean = bendLean(track.curveAt(camU + CAMERA_BACK), me.mounted ? me.speed : 0);
    if (this.camY === null) {
      this.camX = side;
      this.lean = lean;
    } else {
      this.camX = ease(this.camX, side, SIDE_RATE, frameDt);
      this.lean = ease(this.lean, lean, LEAN_RATE, frameDt);
    }
    const P = track.place(camU, this.camX, 0, this.p);
    const origin = { x: P.x, z: P.z };
    const camTarget = track.smoothHeight(camU) + CAMERA_HEIGHT + me.height * CAMERA_JUMP_FOLLOW;
    const meU = camU + CAMERA_BACK;
    const T = track.place(meU + LOOK_AHEAD, me.x * 0.9, 0, this.lookAt);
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
    camera.lookAt(T.x - origin.x, this.lookY, T.z - origin.z);
    camera.rotateZ(-this.lean); // rolling right is turning about the view clockwise
    camera.updateMatrixWorld();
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
    const { track, camera } = this;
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
    this.lastCamU = camU;
    track.focus(camU);
    track.road.keepNear(camU);
    this.gatherNear(camU);
    const across = tv.x * 0.5 + tv.side;
    const P = track.place(camU, across, 0, this.p);
    const origin = { x: P.x, z: P.z };
    // Over the land beside the road the height counts from the ground there.
    const rounded = track.smoothHeight(camU) - P.y;
    this.camY = Math.max(P.y, track.groundAt(camU, across)) + rounded + tv.up;
    const T = track.place(me.s + tv.ahead, tv.x * 0.7, 0, this.lookAt);
    this.lookY = track.smoothHeight(me.s + tv.ahead) + LOOK_HEIGHT;
    camera.position.set(0, this.camY, 0);
    camera.lookAt(T.x - origin.x, this.lookY, T.z - origin.z);
    camera.updateMatrixWorld();
    return { camU, meU: me.s, origin };
  }

  /// Through the rider's eyes (M32 D): from the saddle along the road, over
  /// the horse's head (the rider isn't drawn: drawRiders). It goes where the
  /// horse goes, jumps and ramps too, but doesn't hop with the stride.
  placeEyes(me, shot, frameDt) {
    const { track, camera } = this;
    const camU = me.s - shot.back;
    this.lastCamU = camU;
    this.tv = null; // the next camera starts afresh
    track.focus(camU);
    track.road.keepNear(camU);
    this.gatherNear(camU);
    const lift = me.height > 0 ? me.height : this.rampLift(me.s, me.x);
    const lean = bendLean(track.curveAt(me.s), me.speed);
    this.lean = shot.cut ? lean : ease(this.lean ?? lean, lean, LEAN_RATE, frameDt);
    const P = track.place(camU, me.x, 0, this.p);
    const origin = { x: P.x, z: P.z };
    this.camY = track.smoothHeight(camU) + shot.up + lift;
    const T = track.place(me.s + shot.ahead, me.x, 0, this.lookAt);
    this.lookY = track.smoothHeight(me.s + shot.ahead) + LOOK_HEIGHT + lift * 0.5;
    camera.position.set(0, this.camY, 0);
    camera.lookAt(T.x - origin.x, this.lookY, T.z - origin.z);
    camera.rotateZ(-this.lean);
    camera.updateMatrixWorld();
    return { camU, meU: me.s, origin };
  }

  /// The ramps and hazard sites on the road around the camera (looked up
  /// again once it has moved GATHER_EVERY m: the ranges are wider than that).
  gatherNear(camU) {
    if (this.gatheredAt !== null && Math.abs(camU - this.gatheredAt) < GATHER_EVERY) return;
    this.gatheredAt = camU;
    const road = this.track.road;
    this.ramps = road.between("obstacles", camU - 40, camU + 120).filter((o) => o.kind === 3);
    this.sites = road.between("sites", camU - 100, camU + TREE_DRAW + 100);
    // A running herd in view (200 m) is up to ~270 m short of its spot.
    this.herdSpots = road.between("stampedes", camU - 100, camU + 500);
    this.mud = road.between("obstacles", camU - DUST_NEAR, camU + DUST_NEAR * 2).filter((o) => o.kind === 1);
  }

  /// Where road position s, x m sideways and `up` m above the road lands,
  /// relative to the camera's origin: { x, y, z, th } (th: road heading).
  at(s, x, up, out = this.p) {
    this.track.place(s, x, up, out);
    out.x -= this.origin.x;
    out.z -= this.origin.z;
    return out;
  }

  /// Screen position of a point on the road, with pixels per metre there,
  /// into `out` ({ sx, sy, scale, depth }; a new object if none), or null
  /// when it is behind the camera.
  project = (s, x, up, out = {}) => {
    const p = this.at(s, x, up, this.projected);
    const v = this.v.set(p.x, p.y, p.z).applyMatrix4(this.camera.matrixWorldInverse);
    const depth = -v.z;
    if (depth < 0.5) return null;
    v.applyMatrix4(this.camera.projectionMatrix);
    out.sx = ((v.x + 1) / 2) * this.w;
    out.sy = ((1 - v.y) / 2) * this.h;
    out.scale = this.h / (2 * this.tanHalf * depth);
    out.depth = depth;
    return out;
  };

  /// Places `obj` at road position s, x sideways, `up` above the road,
  /// facing along the road turned by `yaw`, pitched with the slope unless
  /// it is in the air, leaning by `roll`.
  placeObject(obj, s, x, up, yaw = 0, roll = 0) {
    const p = this.at(s, x, up);
    obj.position.set(p.x, p.y, p.z);
    obj.rotation.set(up > 0.05 ? 0 : Math.atan(this.track.smoothSlope(s)), -p.th + yaw, roll);
    return p;
  }

  /// A soft shadow on the road at s, x: rx across, rz along.
  blob(s, x, rx, rz, yaw = 0) {
    if (this.blobCount >= MAX_SHADOWS) return;
    const p = this.at(s, x, 0.04);
    this.e.set(Math.atan(this.track.smoothSlope(s)), -p.th + yaw, 0);
    this.q.setFromEuler(this.e);
    this.m.compose(this.v.set(p.x, p.y, p.z), this.q, this.sc.set(rx, 1, rz));
    this.blobs.setMatrixAt(this.blobCount++, this.m);
  }

  /// A horse's shadows at s, x (`height` m up, `shrink` 0-1 in the air,
  /// facing `yaw`): the soft one under it and the one it casts away from the sun.
  horseShadow(s, x, height, shrink, yaw) {
    const th = this.at(s, x, 0).th;
    // The shadow's way in the road's terms: along it and to the right.
    const along = SHADOW_DIR[0] * Math.sin(th) - SHADOW_DIR[1] * Math.cos(th);
    const across = SHADOW_DIR[0] * Math.cos(th) + SHADOW_DIR[1] * Math.sin(th);
    this.blob(s + along * SHADOW_NUDGE, x + across * SHADOW_NUDGE, 0.55 * shrink, 1.25 * shrink, yaw);
    if (this.inShadowMap(s)) return; // the sun casts a real one
    const reach = (CAST_FROM + height) * SHADOW_REACH;
    this.blob(s + along * reach, x + across * reach, 0.42 * shrink, CAST_LENGTH * SHADOW_REACH,
      -Math.atan2(across, along));
  }

  /// Hoof dust behind horses at a canter or gallop near the player (see DUST).
  /// Puffs are 3D particles (dust.js) kicked back and up from the hooves.
  kickUpDust(view, dt) {
    const perMetre = (this.h * this.ratio) / (2 * Math.tan((this.camera.fov * Math.PI) / 360));
    this.dust.update(this.origin, dt, perMetre);
    if (dt <= 0) return;
    let live = this.dust.live();
    const meU = this.camU + CAMERA_BACK;
    const kind = this.regionAt(meU);
    const pal = this.track.paletteAt(meU).lin;
    const dust = this.dustColor(meU);
    const wet = (view.rain ?? 0) > 0.5;
    for (const r of view.riders) {
      if (!r.mounted || r.height > 0 || r.gait < 2 || Math.abs(r.s - meU) > DUST_NEAR) continue;
      const muddy = this.inMud(r.s, r.x);
      const amount = muddy ? 1.2 : wet ? 0.8 : DUST[kind];
      const anim = this.anim.get(r.id);
      anim.dust = Math.min(2, (anim.dust ?? 0) + dt * DUST_RATE * this.look.dust * amount * (r.gait === 3 ? 1 : 0.5));
      for (; anim.dust >= 1; anim.dust--) {
        if (live >= DUST_MAX * this.look.dust) continue;
        live++;
        const splash = wet && !muddy;
        const p = this.at(r.s - 0.7 - Math.random() * 0.5, r.x + (Math.random() - 0.5) * 0.6, 0.15);
        // Thrown back against the way the road runs, up, and a little aside.
        const back = 1 + Math.random() * 1.5;
        const aside = (Math.random() - 0.5) * 1.2;
        const [vx, vz] = [-Math.sin(p.th) * back + Math.cos(p.th) * aside, Math.cos(p.th) * back + Math.sin(p.th) * aside];
        this.dust.add(this.origin, p.x, p.y, p.z, vx, (splash ? 1.6 : 0.8) + Math.random() * 0.6, vz,
          (0.5 + Math.random() * 0.4) * (splash ? 0.6 : 1), splash ? 0.45 : 0.8 + Math.random() * 0.4,
          muddy ? pal.mud : splash ? SPLASH : dust);
      }
    }
  }

  /// Snow, leaves and rain falling round the camera (downfall.js), as the
  /// region and the weather at road position `meU` have it.
  dropDown(meU, dt) {
    const { a, b, u } = this.track.regionMix(meU);
    const weight = (kind) => (a === kind ? 1 - u : 0) + (b === kind ? u : 0);
    const pixels = [this.w * this.ratio, this.h * this.ratio];
    smokeScale.value = pixels[1] / (2 * this.tanHalf);
    this.downfall.update({ rain: this.weather.rain, snow: weight(SNOW), leaves: weight(FOREST) }, this.camera, this.origin,
      dt, this.look.fall, wind.strength.value, pixels, smokeScale.value);
  }

  /// Is (s, x) over the hole of a broken bridge (off its beam)?
  inHole(s, x) {
    for (const r of this.track.rivers) {
      const d = s - r.s;
      if (d >= 0 && d <= r.len && (x < r.beamMin || x > r.beamMax)) return true;
    }
    return false;
  }

  /// Height of a ramp's slope under (s, x), 0 off ramps (looks only).
  rampLift(s, x) {
    for (const r of this.ramps) {
      const d = s - r.s;
      if (d >= 0 && d <= r.len && x >= r.xMin && x <= r.xMax) return RAMP.height * (d / r.len);
    }
    return 0;
  }

  drawRiders(view, now) {
    const { world } = this;
    this.auras.begin(now);
    for (const r of view.riders) {
      const look = lookFor(r.id, r.id === this.playerId, view.isBot(r.id));
      let entry = this.meshes.get(r.id);
      if (!entry || entry.key !== look.key) {
        if (entry) this.removeMeshes(entry);
        entry = { key: look.key, horse: createHorse(look), person: createPerson(look) };
        entry.horse.receiveShadow = entry.person.receiveShadow = false;
        this.meshes.set(r.id, entry);
        this.scene.add(entry.horse, entry.person);
      }
      entry.frame = this.frameNo;
      const a = this.anim.get(r.id);
      entry.horse.castShadow = entry.person.castShadow = this.look.shadows >= SHADOWS_RIDERS;
      setDetail(entry.horse, (r.mounted ? r.s : r.horseS) - this.camU);
      setDetail(entry.person, r.s - this.camU);
      const fx = r.mounted ? r.effects : 0;
      // Stumbling: the horse lurches from side to side.
      const wobble = fx & FX_STUMBLE ? Math.sin(now * 28) * 0.5 : 0;
      if (r.mounted) {
        const kickAmount = !r.kicking ? 0
          : r.kickTime < world.kickWindup ? r.kickTime / world.kickWindup
            : Math.max(0, 1 - (r.kickTime - world.kickWindup) / (world.kickDuration - world.kickWindup));
        // Riding up a ramp (too slowly to fly off it, or just before the lip).
        const lift = r.height > 0 ? r.height : this.rampLift(r.s, r.x);
        this.placeObject(entry.horse, r.s, r.x, lift, a.yaw, -(a.lean + wobble) * 0.12);
        if (fx & FX_SHIELD) this.placeObject(this.auras.shield(), r.s, r.x, lift + BUBBLE_UP, a.yaw);
        if (fx & FX_THUNDER) {
          const { mesh, yaw } = this.auras.sparks(r.id);
          this.placeObject(mesh, r.s, r.x, lift, yaw);
        }
        poseHorse(entry.horse, {
          phase: a.phase, gait: r.gait, speed: r.speed, tuck: Math.min(1, r.height * 4), kick: kickAmount,
          kickSide: r.kickSide, horseKick: (fx & FX_THUNDER_KICK) !== 0, time: now + r.id, wind: wind.strength.value,
          riderless: view.broadcast && r.id === this.eyesOf, // we look through their eyes
        });
        entry.person.visible = false;
        this.pressPrints(r, a);
        this.horseShadow(r.s, r.x, lift, Math.max(0.4, 1 - lift * 0.15), a.yaw);
      } else {
        // A horse that just lost its rider rears up once.
        const rear = a.downFor < HORSE_REAR_TIME ? Math.sin((a.downFor / HORSE_REAR_TIME) * Math.PI) : 0;
        // Fell through a broken bridge: horse and rider are in the river.
        const sunk = this.inHole(r.s, r.x) ? 0.4 - WATER_DOWN : 0;
        this.placeObject(entry.horse, r.horseS, r.horseX, sunk);
        poseHorse(entry.horse, {
          phase: a.horsePhase, gait: gaitForSpeed(r.horseSpeed), speed: r.horseSpeed, rear, riderless: true,
          time: now + r.id, wind: wind.strength.value,
        });
        if (!sunk) this.horseShadow(r.horseS, r.horseX, 0, 1, 0);
        const back = r.horseS - r.s < 0;
        const mode = a.spin ? "tumble" : r.running ? "run" : "lie";
        this.placeObject(entry.person, r.s, r.x, sunk, mode === "run" && back ? Math.PI : 0);
        posePerson(entry.person, { phase: a.phase, mode, spin: a.spin });
        entry.person.visible = true;
        if (!sunk) this.blob(r.s, r.x, 0.4, mode === "lie" ? 0.9 : 0.4);
      }
    }
    this.auras.end();
    for (const [id, entry] of this.meshes) {
      if (entry.frame === this.frameNo) continue;
      this.removeMeshes(entry);
      this.meshes.delete(id);
    }
  }

  removeMeshes(entry) {
    this.scene.remove(entry.horse, entry.person);
    entry.horse.skeleton.dispose();
    entry.person.skeleton.dispose();
  }

  drawOrbs(list, now) {
    while (this.orbs.length < list.length) {
      const ball = new THREE.Mesh(this.orbGeometry, this.orbMaterial);
      const glow = new THREE.Sprite(this.glowMaterial);
      glow.scale.set(2, 2, 1);
      ball.add(glow);
      this.scene.add(ball);
      this.orbs.push(ball);
    }
    this.orbs.forEach((ball, i) => {
      const o = list[i];
      ball.visible = !!o;
      if (!o) return;
      const p = this.at(o.s, o.x, ORB_HEIGHT + Math.sin(now * 3 + o.s) * 0.12);
      ball.position.set(p.x, p.y, p.z);
      ball.rotation.y = now * 1.5;
      this.blob(o.s, o.x, 0.35, 0.35);
    });
  }

  /// Fire Rockets in flight: a small rocket with a flickering flame and a
  /// smoke trail, moved on between updates; a fireball where one ends.
  drawRockets(entities, now) {
    this.rockets ??= new Map(); // id -> { mesh, flame, s, x, at (when s last changed), smokeAt }
    const seen = new Set();
    for (const e of entities) {
      if (e.kind !== ENTITY_ROCKET) continue;
      seen.add(e.id);
      let r = this.rockets.get(e.id);
      if (!r) {
        r = { ...rocketMesh(), s: e.s, x: e.x, at: now, smokeAt: 0 };
        this.scene.add(r.mesh);
        this.rockets.set(e.id, r);
      }
      if (e.s !== r.s) Object.assign(r, { s: e.s, x: e.x, at: now });
      const s = r.s + ROCKET_SPEED * Math.min(now - r.at, 0.06);
      this.placeObject(r.mesh, s, r.x, ROCKET_UP);
      r.flame.scale.set(1, 1, 0.8 + Math.random() * 0.6);
      r.drawnS = s;
      if (now - r.smokeAt > SMOKE_EVERY) {
        r.smokeAt = now;
        trail(this.dust, this.origin, this.at(s - 0.4, r.x, ROCKET_UP));
      }
    }
    for (const [id, r] of this.rockets) {
      if (seen.has(id)) continue;
      explode(this.dust, this.origin, this.at(r.drawnS ?? r.s, r.x, ROCKET_UP), this.look.dust);
      this.scene.remove(r.mesh);
      this.rockets.delete(id);
    }
  }

  /// One more vine to draw (each fades on its own, so has its material).
  addVine() {
    const vine = new THREE.Mesh(this.vineGeometry, new THREE.MeshLambertMaterial({ vertexColors: true, transparent: true }));
    this.scene.add(vine);
    this.vines.push(vine);
    return vine;
  }

  drawVines(entities) {
    const list = entities.filter((e) => e.kind === 0 && e.ttl > 0);
    while (this.vines.length < list.length) this.addVine();
    this.vines.forEach((vine, i) => {
      const e = list[i];
      vine.visible = !!e;
      if (!e) return;
      this.placeObject(vine, e.s, e.x, 0.01);
      vine.material.opacity = Math.min(1, e.ttl / VINE_FADE);
    });
  }

  /// Hazard trees (standing and leaning toward the road, falling, lying
  /// across it) and rockfall boulders (dropping in from the side, then on
  /// the road).
  drawHazards(entities) {
    const fallen = new Map(); // site id -> its tree entity
    for (const e of entities) if (e.kind === ENTITY_TREE) fallen.set(e.owner, e);
    this.drawBoulders(entities.filter((e) => e.kind === ENTITY_BOULDER));
    this.drawTrees(fallen);
  }

  /// Rockfall boulders: dropping in from the side of their site, then on
  /// the road. Meshes are made as boulders appear and go with them.
  drawBoulders(boulders) {
    const edge = this.track.edge;
    const seen = new Set();
    for (const e of boulders) {
      seen.add(e.id);
      const site = this.sites.find((x) => x.id === e.owner);
      const mesh = this.boulderMesh(e);
      mesh.castShadow = this.look.shadows >= SHADOWS_ALL;
      const falling = e.phase === PHASE_FALLING;
      const u = falling ? Math.max(0, Math.min(1, (this.fallTime + this.downTime - e.ttl) / this.fallTime)) : 1;
      const fromX = (site?.side ?? 1) * (edge + BOULDER_FROM);
      const x = fromX + (e.x - fromX) * u;
      this.placeObject(mesh, e.s, x, BOULDER_DROP * (1 - u * u), 0, (1 - u) * 5 * (site?.side ?? 1));
      this.blob(e.s, x, 0.5 + 0.4 * u, 0.5 + 0.4 * u);
    }
    dropMeshes(this.scene, this.boulders, seen);
  }

  /// Boulder `e`'s mesh, made the first time it is seen.
  boulderMesh(e) {
    let mesh = this.boulders.get(e.id);
    if (!mesh) {
      const b = new MeshBuilder();
      const h = hash(e.id * 31 + 5);
      OBJECTS.boulder(b, 0, 0, 0, 1, (h % 628) / 100, this.track.paletteAt(e.s).lin, h);
      shadeFoot(b, 0, 0);
      mesh = new THREE.Mesh(b.geometry(), this.materials.scenery);
      mesh.receiveShadow = true;
      this.scene.add(mesh);
      this.boulders.set(e.id, mesh);
    }
    return mesh;
  }

  /// Every tree site near the camera: leaning toward the road, falling,
  /// lying across it, or cleared away (`fallen`: site id -> its tree
  /// entity). Trees out of range go (built again on coming near).
  drawTrees(fallen) {
    const edge = this.track.edge;
    const total = this.fallTime + this.downTime + this.rearmTime;
    const shown = new Set();
    for (const site of this.sites) {
      if (site.kind !== 0) continue;
      const d = site.s - this.camU;
      if (d < -60 || d > TREE_DRAW) continue;
      shown.add(site.id);
      let mesh = this.trees.get(site.id);
      if (!mesh) {
        mesh = this.treeMesh(site);
        this.scene.add(mesh);
        this.trees.set(site.id, mesh);
      }
      mesh.castShadow = this.look.shadows >= SHADOWS_ALL;
      const e = fallen.get(site.id);
      // Cleared away: nothing until the site re-arms (then it stands again).
      mesh.visible = !e || e.phase <= PHASE_DOWN;
      if (!mesh.visible) continue;
      let angle = TREE_LEAN;
      if (e?.phase === PHASE_FALLING) {
        const u = Math.max(0, Math.min(1, (total - e.ttl) / this.fallTime));
        angle = TREE_LEAN + (Math.PI / 2 - TREE_LEAN) * u * u;
      } else if (e) {
        angle = Math.PI / 2;
      }
      const root = site.side * (edge + 1.5);
      this.placeObject(mesh, site.s, root, 0.3 * Math.sin(angle), 0, site.side * angle);
      const lying = Math.sin(angle);
      const mid = root - site.side * this.treeLength * 0.55 * lying;
      this.blob(site.s, mid, 1.6 + this.treeLength * 0.45 * lying, 1.6 - 0.6 * lying);
    }
    dropMeshes(this.scene, this.trees, shown);
  }

  /// Herds of cattle: nowhere to be seen until a rider sets one off (a
  /// stampede entity names the herd as its owner), then rushing in from
  /// beside the road onto their part of it and charging down it against the
  /// riders in a cloud of dust, then off the road again.
  drawStampedes(entities, now) {
    const running = new Map(); // herd id -> its entity
    for (const e of entities) if (e.kind === ENTITY_STAMPEDE) running.set(e.owner, e);
    const shown = new Set();
    for (const spot of this.herdSpots) {
      const e = running.get(spot.id);
      if (!e || e.phase === PHASE_GONE) continue;
      shown.add(spot.id);
      this.drawHerd(spot, e, this.herdOf(spot), now);
    }
    for (const [id, herd] of this.herds) {
      if (shown.has(id)) continue;
      this.removeHerd(herd);
      this.herds.delete(id);
    }
  }

  /// Takes a herd off the scene, and its bones' textures off the graphics chip.
  removeHerd(herd) {
    for (const { mesh } of herd.cows) {
      this.scene.remove(mesh);
      mesh.skeleton.dispose();
    }
  }

  /// The cattle of the herd at `spot`, made the first time it is seen:
  /// rows and columns across its part of the road, a few gaps, each head
  /// with its own coat, stride and place.
  herdOf(spot) {
    let herd = this.herds.get(spot.id);
    if (herd) return herd;
    const [lo, hi] = this.herdBand(spot.x);
    const cols = Math.max(2, Math.round((hi - lo) / HERD_COL_GAP));
    const cows = [];
    for (let r = 0; r < HERD_ROWS; r++) {
      for (let c = 0; c < cols; c++) {
        const h = hash(spot.id * 131 + r * 17 + c);
        if (h % 5 === 0) continue;
        const u = (shift) => ((h >>> shift) % 100) / 100;
        const mesh = createCow(h >>> 3);
        this.scene.add(mesh);
        cows.push({ mesh, r, c, dx: (u(5) - 0.5) * 0.8, ds: (u(12) - 0.5) * 1.4, phase: (h % 628) / 100,
          rate: 0.9 + u(9) * 0.2 });
      }
    }
    herd = { cows, cols, lo, hi, lastS: null, at: 0, dustAt: 0 };
    this.herds.set(spot.id, herd);
    return herd;
  }

  /// The sideways range a running herd centred at x covers, as
  /// `hazards::stampede_band`: from its side's edge in to |x| past the centre.
  herdBand(x) {
    const side = Math.sign(x) || 1;
    const inner = x - (this.world.halfWidth - Math.abs(x)) * side;
    const outer = this.track.edge * side;
    return [Math.min(inner, outer), Math.max(inner, outer)];
  }

  /// One herd, running or leaving the road (`e`, its entity).
  drawHerd(spot, e, herd, now) {
    const side = Math.sign(spot.x) || 1;
    const edge = this.track.edge;
    // Moved on between updates at the herd's speed (like rockets).
    if (e.s !== herd.lastS) Object.assign(herd, { lastS: e.s, at: now });
    const front = e.s - this.herdSpeed * Math.min(now - herd.at, 0.1);
    const elapsed = this.herdRun + this.herdLeave + this.herdRearm - e.ttl;
    const smooth = (u) => { const v = Math.max(0, Math.min(1, u)); return v * v * (3 - 2 * v); };
    // 0 beside the road, 1 across its part of it.
    const onRoad = smooth(elapsed / HERD_ENTER) * (1 - smooth((elapsed - this.herdRun) / this.herdLeave));
    const shadows = this.look.shadows >= SHADOWS_ALL;
    const pose = (this.cowPose ??= { gait: 3 }); // one object for every head (less garbage)
    for (let k = 0; k < herd.cows.length; k++) {
      const cow = herd.cows[k];
      const s = front + 1 + cow.r * HERD_ROW_GAP + cow.ds;
      const onX = herd.lo + ((cow.c + 0.5) * (herd.hi - herd.lo)) / herd.cols + cow.dx;
      const offX = side * (edge + HERD_FROM + cow.c * 1.6) + cow.dx;
      const x = offX + (onX - offX) * onRoad;
      setDetail(cow.mesh, s - this.camU);
      // Turned toward the road while rushing onto it (or off it).
      const turn = (onRoad > 0 && onRoad < 1 ? 0.6 : 0) * -side * (elapsed < this.herdRun ? 1 : -1);
      this.placeObject(cow.mesh, s, x, 0, Math.PI + turn);
      // Far away, every other frame will do (M25 C); posed at once when new.
      if (!cow.posed || posedOnFrame(k, s - this.camU, this.frameNo)) {
        cow.posed = true;
        pose.phase = cow.phase + elapsed * Math.PI * 2 * 1.9 * cow.rate;
        pose.speed = this.herdSpeed;
        pose.time = now;
        pose.wind = wind.strength.value;
        poseCow(cow.mesh, pose);
      }
      // Real shadows only where the shadow map reaches (the blob stays).
      cow.mesh.castShadow = shadows && this.inShadowMap(s);
      this.blob(s, x, 0.6, 1.0);
    }
    // Dust kicked up behind a running herd.
    if (herd.cows.length && now - herd.dustAt > HERD_DUST_EVERY && Math.abs(front - this.camU) < HERD_DUST_NEAR) {
      herd.dustAt = now;
      const cow = herd.cows[Math.floor(Math.random() * herd.cows.length)];
      const x = herd.lo + ((cow.c + 0.5) * (herd.hi - herd.lo)) / herd.cols;
      this.groundPuff(front + 2 + cow.r * HERD_ROW_GAP, x * onRoad + (1 - onRoad) * side * edge, 1.5, 0.9, 4);
    }
  }

  /// A tree for a hazard site, standing upright at the origin, in the
  /// region's kind and colours (the trunk is as long as the fallen tree).
  treeMesh(site) {
    const { a } = this.track.regionMix(site.s);
    const h = hash(site.id * 17 + 3);
    const kind = a === SNOW ? "snowpine" : a === FOREST && h % 2 ? "pine" : "tree";
    const b = new MeshBuilder();
    OBJECTS[kind](b, 0, 0, 0, this.treeLength, (h % 628) / 100, this.track.paletteAt(site.s).lin, h, 0);
    shadeFoot(b, 0, 0);
    const mesh = new THREE.Mesh(b.geometry(), this.materials.scenery);
    mesh.receiveShadow = true;
    return mesh;
  }

  /// Everything flat on top of the 3D picture.
  drawOverlay(view, frameDt, now) {
    const { overlay, items } = this;
    overlay.clear();
    overlay.age(frameDt);
    // Particles and marks over riders, drawn far to near. Their objects are
    // reused frame after frame (less garbage).
    items.length = 0;
    for (const p of overlay.particles) {
      if (view.broadcast && p.type === "popup") continue; // the picture alone (tv.js)
      const item = this.project(p.s, p.x, 0, this.nextItem());
      if (!item) continue;
      item.particle = p;
      items.push(item);
    }
    // The air wake of the rider ahead (drawn under everything else).
    const leader = view.broadcast ? null : this.wakeLeader(view);
    if (leader) overlay.wakeStreamers(this.project, leader, view.wake ?? 0, now);
    for (const r of view.riders) {
      const fx = r.mounted ? r.effects & (FX_WIND | FX_SLINGSHOT) : 0; // the rest is in the world (drawRiders)
      const bounty = r.mounted && this.bounty?.id === r.id && !view.broadcast;
      const stunned = !r.mounted && !r.running && !this.anim.get(r.id)?.spin;
      const named = r.id !== this.myId && view.nameOf;
      if (!fx && !bounty && !stunned && !named) continue;
      const item = this.project(r.s, r.x, r.mounted ? r.height : 0, this.nextItem());
      if (!item) continue;
      const tag = named ? Math.min(1, (NAME_GONE - item.depth) / (NAME_GONE - NAME_FULL)) : 0;
      if (!fx && !bounty && !stunned && tag <= 0) continue;
      item.particle = null;
      item.rider = r;
      item.fx = fx;
      item.bounty = bounty;
      item.stunned = stunned;
      item.tag = tag;
      items.push(item);
    }
    items.sort(fartherFirst);
    for (const item of items) {
      if (item.particle) overlay.particle(item.particle, item);
      else this.riderMarks(item, view, now);
    }

    if (view.me.mounted && (!view.broadcast || this.eyesOf !== null)) {
      // Speed lines from 65% of top speed, all of them when boosted, more
      // the stronger the slipstream.
      const top = this.world.topSpeed;
      const fast = Math.max(0, Math.min(1, (view.me.speed - 0.65 * top) / (0.6 * top)));
      overlay.speedLines(Math.min(1, fast + 0.45 * (view.wake ?? 0)), view.boosted);
    }
  }

  /// An object for the overlay's next item this frame (from the pool).
  nextItem() {
    const pool = this.itemPool;
    const n = this.items.length;
    if (n === pool.length) pool.push({});
    return pool[n];
  }

  /// A rider's name tag and marks on the overlay (an item of drawOverlay).
  riderMarks({ rider: r, sx, sy, scale, fx, bounty, stunned, tag }, view, now) {
    const { overlay } = this;
    if (tag > 0) {
      const up = r.mounted ? 0 : r.running ? -0.9 : -2.2; // lower over riders on foot
      overlay.nameTag(sx, sy + up * scale, scale, view.nameOf(r.id), lookFor(r.id, false, view.isBot(r.id)).shirt, tag);
    }
    if (fx & FX_WIND) overlay.windTrail(sx, sy, scale, now);
    if (fx & FX_SLINGSHOT) overlay.slingshotGust(sx, sy, scale, now);
    if (bounty) overlay.bountyMark(sx, sy, scale, this.bounty.value);
    if (stunned) overlay.stars(sx, sy, scale, this.anim.get(r.id).phase);
  }

  /// Per-rider gait phase, lean, heading and loose-horse phase, driven by
  /// movement.
  animate(riders, frameDt) {
    for (const r of riders) {
      let a = this.anim.get(r.id);
      if (!a) {
        a = { phase: Math.random() * 6, horsePhase: 0, lean: 0, yaw: 0, s: r.s, x: r.x, horseS: r.horseS,
          mounted: r.mounted, downFor: r.mounted ? 0 : HORSE_REAR_TIME, spin: 0 };
        this.anim.set(r.id, a);
      }
      a.frame = this.frameNo;
      if (frameDt > 0) {
        const ds = r.s - a.s;
        const dHorse = r.horseS - a.horseS;
        if (Math.abs(ds) < 30) {
          const stride = r.mounted ? STRIDE_BY_GAIT[r.gait] : RUN_STRIDE;
          if (r.mounted || r.running) a.phase += (Math.abs(ds) / stride) * Math.PI * 2;
          const vx = (r.x - a.x) / frameDt;
          const lean = r.mounted ? Math.max(-1, Math.min(1, vx / 5)) : 0;
          const yaw = r.mounted ? -Math.atan2(vx, Math.max(3, r.speed)) * 0.8 : 0;
          const follow = Math.min(1, frameDt * 8);
          a.lean += (lean - a.lean) * follow;
          a.yaw += (Math.max(-0.5, Math.min(0.5, yaw)) - a.yaw) * follow;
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
    for (const [id, a] of this.anim) if (a.frame !== this.frameNo) this.anim.delete(id);
  }
}

/// Overlay items, far to near.
function fartherFirst(p, q) {
  return q.depth - p.depth;
}

function gaitForSpeed(speed) {
  return speed > 18 ? 3 : speed > 11 ? 2 : speed > 5 ? 1 : 0;
}

// ---- Materials and textures (made once) -----------------------------------------

function makeMaterials(gl, billboardTexture) {
  const aniso = Math.min(8, gl.capabilities.getMaxAnisotropy());
  return {
    // The ground's patterns, one a colour channel, picked by region (M26 D:
    // surfaced; track.js SURFACES).
    terrain: surfaced(new THREE.MeshLambertMaterial({ vertexColors: true, map: groundTexture(aniso) })),
    road: wetted(surfaced(new THREE.MeshLambertMaterial({ vertexColors: true, map: roadTexture(aniso) }))),
    decal: new THREE.MeshLambertMaterial({
      vertexColors: true, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2,
    }),
    // River water: it mirrors the sky (nature.js).
    water: waterMaterial(),
    // Plants sway in the wind, lamps shine (nature.js); buildings and posts stand still.
    scenery: swaying(new THREE.MeshLambertMaterial({ vertexColors: true, side: THREE.DoubleSide })),
    tufts: tuftMaterial(),
    life: lifeMaterials(),
    // Billboard faces: lit boards, so not shaded nor tone mapped: the art
    // shows as drawn (fog still applies).
    billboard: new THREE.MeshBasicMaterial({ map: billboardTexture, toneMapped: false }),
    shadow: new THREE.MeshBasicMaterial({
      color: 0x000000, map: blobTexture(), transparent: true, opacity: SCENERY_BLOB_DARK, depthWrite: false,
      polygonOffset: true, polygonOffsetFactor: -4, polygonOffsetUnits: -4,
    }),
  };
}

// The ground's patterns (M26 D): beyond DETAIL_NEAR m from the camera the
// pattern is more and more (up to DETAIL_FAR_MIX at DETAIL_FAR m) the same
// texture DETAIL_FAR_SCALE times as large, so it doesn't repeat visibly.
const DETAIL_NEAR = 20;
const DETAIL_FAR = 90;
const DETAIL_FAR_MIX = 0.6;
const DETAIL_FAR_SCALE = 0.23;

/// Lets the ground's material draw the pattern of its surface: each colour
/// channel of its texture is one pattern (brightness), and the `surface`
/// attribute says how much of each (track.js SURFACES).
function surfaced(material) {
  const f = (v) => v.toFixed(3);
  material.onBeforeCompile = (shader) => {
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nattribute vec3 surface;\nvarying vec3 vSurface;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvSurface = surface;");
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", "#include <common>\nvarying vec3 vSurface;")
      .replace("#include <map_fragment>", `#ifdef USE_MAP
	float detailFar = 0.0;
	#ifdef USE_FOG
		detailFar = smoothstep( ${f(DETAIL_NEAR)}, ${f(DETAIL_FAR)}, length( vFogRel ) ) * ${f(DETAIL_FAR_MIX)};
	#endif
	vec3 detail = mix( texture2D( map, vMapUv ).rgb, texture2D( map, vMapUv * ${f(DETAIL_FAR_SCALE)} ).rgb, detailFar );
	diffuseColor.rgb *= dot( detail, vSurface );
#endif`);
  };
  return material;
}

/// A canvas of `w` x `h` filled per pixel by f(x, y) -> brightness 0-1, or
/// [r, g, b] (a pattern a channel).
function dataTexture(w, h, f, aniso) {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d");
  const img = g.createImageData(w, h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const value = f(x, y);
      const rgb = typeof value === "number" ? [value, value, value] : value;
      const o = (y * w + x) * 4;
      for (let k = 0; k < 3; k++) img.data[o + k] = Math.max(0, Math.min(255, Math.round(rgb[k] * 255)));
      img.data[o + 3] = 255;
    }
  }
  g.putImageData(img, 0, 0);
  const t = new THREE.CanvasTexture(c);
  t.wrapS = THREE.RepeatWrapping;
  t.wrapT = THREE.RepeatWrapping;
  t.anisotropy = aniso;
  t.colorSpace = THREE.NoColorSpace; // brightness multiplier, not a colour
  return t;
}

/// Tileable value noise on a grid of `cells` across and `cellsV` along, 0-1.
function tileNoise(cells, seed, cellsV = cells) {
  const r = (i, j) => {
    let h = Math.imul(((i % cells) + cells) % cells, 73856093) ^ Math.imul(((j % cellsV) + cellsV) % cellsV, 19349663) ^ seed;
    h = Math.imul(h ^ (h >>> 13), 0x5bd1e995);
    return ((h ^ (h >>> 15)) >>> 0) / 4294967296;
  };
  return (u, v) => {
    const x = u * cells;
    const y = v * cellsV;
    const i = Math.floor(x);
    const j = Math.floor(y);
    const fx = x - i;
    const fy = y - j;
    const sx = fx * fx * (3 - 2 * fx);
    const sy = fy * fy * (3 - 2 * fy);
    const a = r(i, j) + (r(i + 1, j) - r(i, j)) * sx;
    const b = r(i, j + 1) + (r(i + 1, j + 1) - r(i, j + 1)) * sx;
    return a + (b - a) * sy;
  };
}

/// The ground beside the road, 6 m a tile: red grass (blades), green sand (wind ripples), blue snow (smooth, with glints).
function groundTexture(aniso) {
  const big = tileNoise(8, 1);
  const mid = tileNoise(32, 2);
  const fine = tileNoise(128, 3);
  const blades = tileNoise(256, 6, 24); // thin and long: blades
  const grain = tileNoise(256, 7);
  return dataTexture(256, 256, (x, y) => {
    const u = x / 256;
    const v = y / 256;
    const grass = 0.78 + big(u, v) * 0.08 + mid(u, v) * 0.08 + fine(u, v) * 0.08 +
      (blades(u, v) - 0.5) * 0.12 - (Math.random() < 0.04 ? 0.08 : 0);
    const ripple = Math.sin(Math.PI * 2 * (v * 14 + u * 2 + mid(u, v) * 0.9));
    const sand = 0.83 + ripple * 0.05 + big(u, v) * 0.06 + (grain(u, v) - 0.5) * 0.07;
    const snow = 0.9 + big(u, v) * 0.05 + mid(u, v) * 0.03 + (Math.random() < 0.012 ? 0.1 : 0);
    return [grass, sand, snow];
  }, aniso);
}

/// The road, across its width and 20 m along a tile: red dirt (hoof-worn
/// tracks, pebbles), green cobbles (in rows, each stone its own shade), blue
/// asphalt (fine grain, patches).
function roadTexture(aniso) {
  const big = tileNoise(4, 8);
  const mid = tileNoise(16, 4);
  const fine = tileNoise(64, 5);
  const grain = tileNoise(128, 9);
  return dataTexture(128, 512, (x, y) => {
    const u = x / 128;
    const v = y / 512;
    // Hoof-worn tracks along the middle of each lane.
    const fromMiddle = Math.abs(((u * 4) % 1) - 0.5); // 0 in a lane's middle, 0.5 at its edges
    const worn = Math.max(0, 1 - fromMiddle * 4) * 0.06;
    const pebble = Math.random() < 0.025 ? (Math.random() < 0.5 ? -0.12 : 0.06) : 0;
    const dirt = 0.84 + mid(u, v) * 0.08 + fine(u, v) * 0.08 - worn + pebble;
    // Cobbles: 32 across, 80 rows along, every other row moved half a stone.
    const row = Math.floor(v * 80);
    const cu = u * 32 + (row % 2) * 0.5;
    const cv = v * 80;
    const gap = Math.min(cu - Math.floor(cu), 1 - (cu - Math.floor(cu)), cv - row, 1 - (cv - row));
    const stone = 0.8 + ((Math.imul(Math.floor(cu) % 32, 7919) ^ Math.imul(row, 104729)) >>> 0) % 100 / 600;
    const cobble = gap < 0.12 ? 0.6 : stone + fine(u, v) * 0.05 - (0.2 - Math.min(0.2, gap)) * 0.3;
    const asphalt = 0.8 + big(u, v) * 0.05 + (grain(u, v) - 0.5) * 0.09 - worn * 0.5;
    return [dirt, cobble, asphalt];
  }, aniso);
}

function blobTexture() {
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const g = c.getContext("2d");
  const grad = g.createRadialGradient(32, 32, 0, 32, 32, 32);
  grad.addColorStop(0, "rgba(255,255,255,1)");
  grad.addColorStop(0.5, "rgba(255,255,255,0.7)");
  grad.addColorStop(1, "rgba(255,255,255,0)");
  g.fillStyle = grad;
  g.fillRect(0, 0, 64, 64);
  return new THREE.CanvasTexture(c);
}

function glowTexture() {
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const g = c.getContext("2d");
  const grad = g.createRadialGradient(32, 32, 0, 32, 32, 32);
  grad.addColorStop(0, "rgba(255,255,255,1)");
  grad.addColorStop(0.25, "rgba(255,255,255,0.5)");
  grad.addColorStop(1, "rgba(255,255,255,0)");
  g.fillStyle = grad;
  g.fillRect(0, 0, 64, 64);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
}

/// Shared parts of the Fire Rocket model (made on first use).
let rocketParts = null;

/// A Fire Rocket: red body, pale nose pointing ahead (-z, like the horse's
/// head), four fins and a flame behind. Returns { mesh, flame }.
function rocketMesh() {
  if (!rocketParts) {
    const along = new THREE.Matrix4().makeRotationX(Math.PI / 2);
    const body = new THREE.CylinderGeometry(0.08, 0.08, 0.6, 10).applyMatrix4(along);
    const nose = new THREE.ConeGeometry(0.08, 0.2, 10).applyMatrix4(new THREE.Matrix4().makeRotationX(-Math.PI / 2))
      .translate(0, 0, -0.4);
    const fin = new THREE.BoxGeometry(0.02, 0.16, 0.16).translate(0, 0.1, 0.24);
    // Tip backward (+z); its base sits at the tail once placed.
    const flame = new THREE.ConeGeometry(0.08, 0.45, 8).applyMatrix4(along);
    rocketParts = {
      body,
      nose,
      fin,
      flame,
      red: new THREE.MeshLambertMaterial({ color: 0xc8321e }),
      pale: new THREE.MeshLambertMaterial({ color: 0xf0e6d2 }),
      fire: new THREE.MeshBasicMaterial({ color: 0xffa62b, transparent: true, opacity: 0.9 }),
    };
  }
  const p = rocketParts;
  const mesh = new THREE.Group();
  mesh.add(new THREE.Mesh(p.body, p.red), new THREE.Mesh(p.nose, p.pale));
  for (let k = 0; k < 4; k++) {
    const fin = new THREE.Mesh(p.fin, p.pale);
    fin.rotation.z = (k * Math.PI) / 2;
    mesh.add(fin);
  }
  // The flame flickers by stretching its holder, which sits at the tail.
  const flameHolder = new THREE.Group();
  flameHolder.position.z = 0.3;
  const flame = new THREE.Mesh(p.flame, p.fire);
  flame.position.z = 0.225;
  flameHolder.add(flame);
  mesh.add(flameHolder);
  return { mesh, flame: flameHolder };
}

/// A tangle of vines lying across the road: a dark patch, arching loops
/// and leaves.
function vineGeometry() {
  const p = new Parts();
  p.ellipsoid([0, 0, 0], [1.25, 0.03, 0.32], 0, "#2c4a1a");
  for (let k = 0; k < 5; k++) {
    const arch = new THREE.TorusGeometry(0.26, 0.035, 5, 10, Math.PI);
    const m = new THREE.Matrix4().compose(
      new THREE.Vector3((k / 4 - 0.5) * 2, 0, (k % 2 ? 0.08 : -0.08)),
      new THREE.Quaternion().setFromEuler(new THREE.Euler(0, 0.4 + k * 0.7, 0)),
      new THREE.Vector3(1, 0.9, 1),
    );
    p.add(arch, m, 0, "#3f7a2a");
    arch.dispose();
  }
  for (let k = 0; k < 7; k++) {
    p.ellipsoid([(k / 6 - 0.5) * 1.9, 0.08, (k % 3 - 1) * 0.12], [0.12, 0.03, 0.06], 0, "#6cb84a", "#6cb84a", [0, k, 0]);
  }
  const g = paint(p.shape());
  g.deleteAttribute("skinIndex");
  g.deleteAttribute("skinWeight");
  return g;
}

/// Removes and frees the meshes in `meshes` (id -> mesh) whose id is not in `keep`.
function dropMeshes(scene, meshes, keep) {
  for (const [id, mesh] of meshes) {
    if (keep.has(id)) continue;
    scene.remove(mesh);
    mesh.geometry.dispose();
    meshes.delete(id);
  }
}
