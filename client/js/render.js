// 3D renderer (three.js, WebGL). The road is a real 3D path built from the
// world's curvature and heights (track.js); static geometry comes in cached
// 100 m chunks (chunks.js); the sky, mountains and lights follow the camera
// (sky.js); horses and riders are skinned low-poly models (models.js); flat
// things like names and "+points" text go on a 2D overlay (overlay.js).
//
// This file: the scene and a frame from start to end, the sun's shadows, orbs and
// the overlay. The camera (cameras.js), the riders (riders.js), hazards and vines
// (hazards.js) and the materials (materials.js) have their own.
//
// Positions are rebased on the camera every frame (floating origin), so float
// precision is the same anywhere on the endless road.

import * as THREE from "../vendor/three/three.module.js";
import { FOREST, SNOW, Track, mix } from "./track.js";
import { BUILD_NOW, Chunks, startChunkWorker } from "./chunks.js";
import { Dust, SPLASH } from "./dust.js";
import { Downfall } from "./downfall.js";
import { Birds, dropLife, lifeMeshes, smokeScale } from "./life.js";
import { Prints } from "./prints.js";
import { Auras, burst } from "./effects.js";
import { Lassos } from "./lasso.js";
import { Glow, sunSpot, toneOf } from "./glow.js";
import { BillboardArt } from "./billboards.js";
import { RAMP } from "./scenery.js";
import { SUN, Sky, clouded, installAir, setDefine } from "./sky.js";
import { FOG_NEAR, Weather, weather } from "./weather.js";
import { FX_SLINGSHOT, FX_WIND, Overlay, WAKE } from "./overlay.js";
import { buildModels, lookFor, material as bodies, rim } from "./models.js";
import { AutoQuality, ratiosFor } from "./quality.js";
import { LOOKS, SHADOWS_ALL, ladder, looksToReady, simplerFrom, snapToTexels, startLevel } from "./graphics.js";
import { Cameras, FOV } from "./cameras.js";
import { DUST_NEAR, Riders } from "./riders.js";
import { Hazards, TREE_DRAW } from "./hazards.js";
import { SCENERY_BLOB_DARK, glowTexture, makeMaterials } from "./materials.js";
import { WIND_CALM, WIND_RAIN, tuftGeometry, tuftMesh, wind } from "./nature.js";

const DRAW_BEHIND = 40; // m behind the camera
const DRAW_BEHIND_BROADCAST = 110; // m: from up high the pack behind the leader is in view
const SHOW_FROM = 500; // m of road ahead built before a new world is shown to somebody riding
/// Hint at the wake of a rider up to this far ahead (metres), even out of it.
const WAKE_HINT = 15;
// Tone mapping (M24 A): "Neutral" keeps the palettes' colours and rolls off
// the brightest ones instead of clipping them to white; a little more
// exposure makes up for the touch of contrast it adds in the dark.
const EXPOSURE = 1.08;
const MAX_PIXEL_RATIO = 2;
const MAX_PIXEL_RATIO_TOUCH = 1.5; // phones: fewer pixels, steadier frame rate
const WIND_CHANGE = 0.5; // 1/s: how fast the wind rises with rain (and calms after)
const ORB_HEIGHT = 1.3; // m above the road
const ORB_RADIUS = 0.35; // m
const MAX_SHADOWS = 256;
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
const RIM = 0.3; // strength of the rim light round riders (models.js rim), by the sky's colour
const NAME_FULL = 40; // m: name tags are fully visible up to here
const NAME_GONE = 70; // m: and faded out here
const GATHER_EVERY = 5; // m the camera moves before the ramps, sites, herds and mud near it are looked up again
const SEEN_ROUND = 8; // m round a horse or a cow: itself and its shadow, twice as long as it is tall
const COARSE_POINTER = matchMedia("(pointer: coarse)");

export class Renderer {
  /// world: { segLen, halfWidth, rumbleWidth, kickWindup, kickDuration,
  ///          kickZone, topSpeed, hazardNumbers ([fall, down, re-arm, tree
  ///          length, deck]), stampedeNumbers ([speed, depth, run, leave,
  ///          re-arm]), road (RoadData: the static world near you) }
  /// options: { antialias (edge smoothing, MSAA; can't change later),
  /// worker (build the world in the chunk worker, M25 D2), groundFirst (draw
  /// the ground before what stands on it, M48 E), rays and tone (the sun's
  /// rays and the regions' colour tone on High, M48 F) }
  constructor(canvas, world, { antialias = true, worker = true, groundFirst = false, rays = true, tone = true } = {}) {
    this.canvas = canvas;
    this.chunkWorker = worker ? startChunkWorker() : null;
    Object.assign(this, { groundFirst, rays, tone });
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
    this.lassos = new Lassos(this.scene);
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
    this.cameras = new Cameras(this);
    this.riders = new Riders(this);
    this.hazards = new Hazards(this);
    this.frustum = new THREE.Frustum(); // what the camera sees this frame
    this.ball = new THREE.Sphere(new THREE.Vector3(), SEEN_ROUND);
    this.m = new THREE.Matrix4();
    this.q = new THREE.Quaternion();
    this.e = new THREE.Euler(0, 0, 0, "YXZ");
    this.v = new THREE.Vector3();
    this.sc = new THREE.Vector3();
    this.p = {};
    this.projected = {}; // project's road point (reused)
    this.items = []; // what the overlay draws this frame, far to near
    this.itemPool = []; // their objects, reused frame after frame
    this.frameNo = 0; // counts frames: meshes and animations not seen this frame go
    this.quality = new AutoQuality(); // how sharp, by how fast frames are
    this.setWorld(world);
    this.resize();
    this.warmUp();
    addEventListener("resize", () => this.resize());
    // The phone took the graphics chip away for a while (another app): three.js
    // sends everything again by itself but the chunks, whose copies are gone.
    canvas.addEventListener("webglcontextrestored", () => {
      this.chunks.dispose();
      this.cover(true);
    });
  }

  /// Readies what first shows up in the middle of a ride (a vine, a
  /// lasso, a shield; rain and snow are always in the scene): the browser
  /// prepares a material when it is first drawn, which would hold up that
  /// frame. They stay in the scene, hidden, so `compile` finds them for other
  /// levels too. The horses' shapes, the river and the grass tufts too.
  warmUp() {
    buildModels();
    const vine = this.hazards.addVine();
    this.auras.warmUp();
    this.lassos.warmUp();
    this.compile([this.look]);
    vine.visible = false;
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
    this.hazards.setWorld(world);
    // Covered until it is built (see `uncover`), not popping up bit by bit.
    this.cover(false);
    this.world = world;
    this.track = new Track(world);
    this.chunks = new Chunks(this.track, world, this.materials, this.statics, this.chunkWorker);
    this.chunks.standingFirst = !this.groundFirst;
    this.chunks.showTufts = this.look.tufts;
    this.chunks.castShadows = this.look.shadows >= SHADOWS_ALL;
    this.ramps = [];
    this.sites = [];
    this.herdSpots = [];
    this.cameras.lastCamU = null;
    this.gatheredAt = null;
    this.clearMoment();
  }

  /// Nothing left of the moment before: we are somewhere else.
  clearMoment() {
    this.lassos.clear();
    this.riders.clear();
    this.cameras.clear();
    this.frozenFor = 0; // s of the game gone by while the picture was held (hit-stop)
    this.overlay.particles = [];
    this.dust.clear();
    this.prints.clear();
  }

  /// A past race watched again jumps to another moment (replay.js).
  cutAway() {
    this.clearMoment();
    this.cameras.director?.jump();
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
    this.cameras.resize(w / h);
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

  /// view: { me (rider), riders (all, including me), bounty ({ id, value }
  /// of the rider in view most worth unseating, or null), wake (0-1, how
  /// strongly a slipstream tows me), boosted (bool), orbs ([{ s, x }] that
  /// are there), entities ([{ kind, s, x, ttl }]), nameOf (id -> display
  /// name), isBot (id -> bool: bots ride in grey), watching (me is a rider we
  /// follow, not the player: no player outfit), playing (false: behind the
  /// menu), steer (-1 to 1, what the player presses now; null: nobody does) },
  /// interpolated.
  /// frameDt: seconds since the last frame (0 while paused).
  draw(view, frameDt) {
    // Hit-stop: keep the last picture on screen for a moment.
    if (performance.now() < (this.frozenUntil ?? 0) && !this.stale) {
      this.frozenFor += frameDt;
      return;
    }
    this.stale = false;
    const { track, camera } = this;
    const me = view.me;
    this.myId = me.id;
    this.playerId = view.watching ? null : me.id;
    this.bounty = view.bounty;
    this.frameNo++;
    // The riders went on meanwhile: over one frame's time that would look like
    // a leap sideways, and twist them.
    this.riders.animate(view.riders, frameDt + this.frozenFor, view.steer ?? null);
    this.frozenFor = 0;
    const now = performance.now() / 1000;
    const { camU, meU, origin } = this.cameras.place(view, frameDt);
    this.origin = origin;
    this.camU = camU;
    this.frustum.setFromProjectionMatrix(this.m.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse));

    // A jump to where nothing is built (a respawn far away, someone else
    // to watch): covered for a moment while the near chunks are built over a
    // few frames, not all in one.
    if (!this.covered && this.chunks.missing(camU)) this.cover(true);
    const behind = view.broadcast ? DRAW_BEHIND_BROADCAST : DRAW_BEHIND;
    // By the view without what speed widens it, or chunks would change shape and back.
    const angle = view.broadcast ? this.cameras.broadcastFov : this.cameras.baseFov;
    this.chunks.simplerFrom = simplerFrom(this.h * this.ratio, Math.tan((angle * Math.PI) / 360));
    const built = this.chunks.update(camU, behind, this.look.drawAhead, origin, this.covered);
    this.setMood(view.rain ?? 0, frameDt);
    this.uncover(built, view.playing);
    const pal = track.paletteAt(meU);
    this.sky.update(0, this.cameras.camY, 0, 0, track.lowest, pal, this.scene.fog, track.treesAt(meU), this.weather.rain);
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
    this.riders.draw(view, now);
    this.riders.kickUpDust(view, frameDt);
    this.dropDown(meU, frameDt);
    this.drawOrbs(view.orbs ?? [], now);
    this.hazards.draw(view.entities ?? [], now);
    this.lassos.draw(view.entities ?? [], view.riders, frameDt, this);
    this.blobs.count = this.blobCount;
    this.blobs.instanceMatrix.needsUpdate = true;

    this.gl.render(this.scene, camera);
    if (this.glowing) this.addGlow(meU);
    this.drawOverlay(view, frameDt, now);
  }

  /// High: the glow, the sun's rays and the tone of the region at road
  /// position `meU` over the finished picture. Rain clouds take the last two away.
  addGlow(meU) {
    const clear = weather.clear.value;
    const sun = this.rays ? sunSpot(this.camera, SUN) : null;
    if (sun) sun.strength *= clear;
    this.glow.apply(this.gl, sun, this.tone ? toneOf(this.track.regionMix(meU), clear) : undefined);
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

  /// Can the camera see a horse or a cow at `place` (from the origin), or the
  /// shadow it casts?
  inView(place) {
    this.ball.center.copy(place);
    return this.frustum.intersectsSphere(this.ball);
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
    out.scale = this.h / (2 * this.cameras.tanHalf * depth);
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

  /// Snow, leaves and rain falling round the camera (downfall.js), as the
  /// region and the weather at road position `meU` have it.
  dropDown(meU, dt) {
    const { a, b, u } = this.track.regionMix(meU);
    const weight = (kind) => (a === kind ? 1 - u : 0) + (b === kind ? u : 0);
    const pixels = [this.w * this.ratio, this.h * this.ratio];
    smokeScale.value = pixels[1] / (2 * this.cameras.tanHalf);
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
      const fx = r.mounted ? r.effects & (FX_WIND | FX_SLINGSHOT) : 0; // the rest is in the world (riders.js)
      const bounty = r.mounted && this.bounty?.id === r.id && !view.broadcast;
      const stunned = !r.mounted && !r.running && !this.riders.anim.get(r.id)?.spin;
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

    if (view.me.mounted && (!view.broadcast || this.cameras.eyesOf !== null)) {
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
    if (stunned) overlay.stars(sx, sy, scale, this.riders.anim.get(r.id).phase);
  }

}

/// Overlay items, far to near.
function fartherFirst(p, q) {
  return q.depth - p.depth;
}

