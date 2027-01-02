// What gets in the riders' way and comes and goes: magic vines, falling trees,
// rockfalls, herds of cattle. Where and when is the game's (shared/src/hazards.rs);
// this draws it (render.js calls `draw` every frame).

import * as THREE from "../vendor/three/three.module.js";
import { shadeFoot } from "./chunks.js";
import { SHADOWS_ALL } from "./graphics.js";
import { Parts, createCow, paint, poseCow, posedOnFrame, setDetail } from "./models.js";
import { wind } from "./nature.js";
import { MeshBuilder, OBJECTS } from "./scenery.js";
import { FOREST, SNOW, hash } from "./track.js";

const VINE_FADE = 3; // s, a vine fades out over its last seconds
const TREE_LEAN = 0.09; // rad: trees that will fall lean toward the road
export const TREE_DRAW = 700; // m ahead (and 60 m behind) standing hazard trees are drawn
const BOULDER_DROP = 11; // m, boulders of a rockfall start this high
const BOULDER_FROM = 9; // m beyond the road edge, on the site's side
// Entity kinds and phases, as Game.entities() gives them.
const ENTITY_TREE = 1;
const ENTITY_BOULDER = 2;
const ENTITY_STAMPEDE = 4;
const PHASE_FALLING = 0;
const PHASE_DOWN = 1;
const PHASE_GONE = 2;
// Herds of cattle (M23): only drawn once they charge, out of nowhere (user,
// 2026-12-12); rows along the road and the room each head takes across;
// how long they take to swing onto the road, from how far beside it.
const HERD_ROWS = 5;
const HERD_ROW_GAP = 3.3;
const HERD_COL_GAP = 2.1;
const HERD_ENTER = 1.2;
const HERD_FROM = 14;
const HERD_DUST_EVERY = 0.06; // s between the puffs a running herd raises, up to HERD_DUST_NEAR m away
const HERD_DUST_NEAR = 160;

export class Hazards {
  /// `stage`: the renderer, for its scene, the road near the camera and what
  /// places things on it.
  constructor(stage) {
    this.stage = stage;
    this.vineGeometry = vineGeometry();
    this.vines = [];
    this.trees = new Map(); // hazard site id -> tree mesh
    this.boulders = new Map(); // entity id -> boulder mesh
    this.herds = new Map(); // herd id -> { cows, lastS, at, dustAt }
  }

  /// Another world: nothing of the one before is left.
  setWorld(world) {
    const none = new Set();
    dropMeshes(this.stage.scene, this.trees, none);
    dropMeshes(this.stage.scene, this.boulders, none);
    for (const herd of this.herds.values()) this.removeHerd(herd);
    this.herds.clear();
    [this.fallTime, this.downTime, this.rearmTime, this.treeLength] = world.hazardNumbers ?? [1.4, 12, 25, 10];
    [this.herdSpeed, , this.herdRun, this.herdLeave, this.herdRearm] = world.stampedeNumbers ?? [10, 18, 25, 2, 30];
  }

  /// This frame's hazards (`entities`: Game.entities()).
  draw(entities, now) {
    this.drawVines(entities);
    this.drawBoulders(entities.filter((e) => e.kind === ENTITY_BOULDER));
    const fallen = new Map(); // site id -> its tree entity
    for (const e of entities) if (e.kind === ENTITY_TREE) fallen.set(e.owner, e);
    this.drawTrees(fallen);
    this.drawStampedes(entities, now);
  }

  /// One more vine to draw (each fades on its own, so has its material).
  addVine() {
    const { stage } = this;
    const vine = new THREE.Mesh(this.vineGeometry, new THREE.MeshLambertMaterial({ vertexColors: true, transparent: true }));
    stage.scene.add(vine);
    this.vines.push(vine);
    return vine;
  }

  drawVines(entities) {
    const { stage } = this;
    const list = entities.filter((e) => e.kind === 0 && e.ttl > 0);
    while (this.vines.length < list.length) this.addVine();
    this.vines.forEach((vine, i) => {
      const e = list[i];
      vine.visible = !!e;
      if (!e) return;
      stage.placeObject(vine, e.s, e.x, 0.01);
      vine.material.opacity = Math.min(1, e.ttl / VINE_FADE);
    });
  }

  /// Rockfall boulders: dropping in from the side of their site, then on
  /// the road. Meshes are made as boulders appear and go with them.
  drawBoulders(boulders) {
    const { stage } = this;
    const edge = stage.track.edge;
    const seen = new Set();
    for (const e of boulders) {
      seen.add(e.id);
      const site = stage.sites.find((x) => x.id === e.owner);
      const mesh = this.boulderMesh(e);
      mesh.castShadow = stage.look.shadows >= SHADOWS_ALL;
      const falling = e.phase === PHASE_FALLING;
      const u = falling ? Math.max(0, Math.min(1, (this.fallTime + this.downTime - e.ttl) / this.fallTime)) : 1;
      const fromX = (site?.side ?? 1) * (edge + BOULDER_FROM);
      const x = fromX + (e.x - fromX) * u;
      stage.placeObject(mesh, e.s, x, BOULDER_DROP * (1 - u * u), 0, (1 - u) * 5 * (site?.side ?? 1));
      stage.blob(e.s, x, 0.5 + 0.4 * u, 0.5 + 0.4 * u);
    }
    dropMeshes(stage.scene, this.boulders, seen);
  }

  /// Boulder `e`'s mesh, made the first time it is seen.
  boulderMesh(e) {
    const { stage } = this;
    let mesh = this.boulders.get(e.id);
    if (!mesh) {
      const b = new MeshBuilder();
      const h = hash(e.id * 31 + 5);
      OBJECTS.boulder(b, 0, 0, 0, 1, (h % 628) / 100, stage.track.paletteAt(e.s).lin, h);
      shadeFoot(b, 0, 0);
      mesh = new THREE.Mesh(b.geometry(), stage.materials.scenery);
      mesh.receiveShadow = true;
      stage.scene.add(mesh);
      this.boulders.set(e.id, mesh);
    }
    return mesh;
  }

  /// Every tree site near the camera: leaning toward the road, falling,
  /// lying across it, or cleared away (`fallen`: site id -> its tree
  /// entity). Trees out of range go (built again on coming near).
  drawTrees(fallen) {
    const { stage } = this;
    const edge = stage.track.edge;
    const total = this.fallTime + this.downTime + this.rearmTime;
    const shown = new Set();
    for (const site of stage.sites) {
      if (site.kind !== 0) continue;
      const d = site.s - stage.camU;
      if (d < -60 || d > TREE_DRAW) continue;
      shown.add(site.id);
      let mesh = this.trees.get(site.id);
      if (!mesh) {
        mesh = this.treeMesh(site);
        stage.scene.add(mesh);
        this.trees.set(site.id, mesh);
      }
      mesh.castShadow = stage.look.shadows >= SHADOWS_ALL;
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
      stage.placeObject(mesh, site.s, root, 0.3 * Math.sin(angle), 0, site.side * angle);
      const lying = Math.sin(angle);
      const mid = root - site.side * this.treeLength * 0.55 * lying;
      stage.blob(site.s, mid, 1.6 + this.treeLength * 0.45 * lying, 1.6 - 0.6 * lying);
    }
    dropMeshes(stage.scene, this.trees, shown);
  }

  /// Herds of cattle: nowhere to be seen until a rider sets one off (a
  /// stampede entity names the herd as its owner), then rushing in from
  /// beside the road onto their part of it and charging down it against the
  /// riders in a cloud of dust, then off the road again.
  drawStampedes(entities, now) {
    const { stage } = this;
    const running = new Map(); // herd id -> its entity
    for (const e of entities) if (e.kind === ENTITY_STAMPEDE) running.set(e.owner, e);
    const shown = new Set();
    for (const spot of stage.herdSpots) {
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
    const { stage } = this;
    for (const { mesh } of herd.cows) {
      stage.scene.remove(mesh);
      mesh.skeleton.dispose();
    }
  }

  /// The cattle of the herd at `spot`, made the first time it is seen:
  /// rows and columns across its part of the road, a few gaps, each head
  /// with its own coat, stride and place.
  herdOf(spot) {
    const { stage } = this;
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
        stage.scene.add(mesh);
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
    const { stage } = this;
    const side = Math.sign(x) || 1;
    const inner = x - (stage.world.halfWidth - Math.abs(x)) * side;
    const outer = stage.track.edge * side;
    return [Math.min(inner, outer), Math.max(inner, outer)];
  }

  /// One herd, running or leaving the road (`e`, its entity).
  drawHerd(spot, e, herd, now) {
    const { stage } = this;
    const side = Math.sign(spot.x) || 1;
    const edge = stage.track.edge;
    // Moved on between updates at the herd's speed (like lassos).
    if (e.s !== herd.lastS) Object.assign(herd, { lastS: e.s, at: now });
    const front = e.s - this.herdSpeed * Math.min(now - herd.at, 0.1);
    const elapsed = this.herdRun + this.herdLeave + this.herdRearm - e.ttl;
    const smooth = (u) => { const v = Math.max(0, Math.min(1, u)); return v * v * (3 - 2 * v); };
    // 0 beside the road, 1 across its part of it.
    const onRoad = smooth(elapsed / HERD_ENTER) * (1 - smooth((elapsed - this.herdRun) / this.herdLeave));
    const shadows = stage.look.shadows >= SHADOWS_ALL;
    const pose = (this.cowPose ??= { gait: 3 }); // one object for every head (less garbage)
    for (let k = 0; k < herd.cows.length; k++) {
      const cow = herd.cows[k];
      const s = front + 1 + cow.r * HERD_ROW_GAP + cow.ds;
      const onX = herd.lo + ((cow.c + 0.5) * (herd.hi - herd.lo)) / herd.cols + cow.dx;
      const offX = side * (edge + HERD_FROM + cow.c * 1.6) + cow.dx;
      const x = offX + (onX - offX) * onRoad;
      setDetail(cow.mesh, s - stage.camU);
      // Turned toward the road while rushing onto it (or off it).
      const turn = (onRoad > 0 && onRoad < 1 ? 0.6 : 0) * -side * (elapsed < this.herdRun ? 1 : -1);
      stage.placeObject(cow.mesh, s, x, 0, Math.PI + turn);
      // Far away, every other frame will do (M25 C), out of view none (M48 C);
      // posed at once when new or back in view.
      if (!stage.inView(cow.mesh.position)) cow.posed = false;
      else if (!cow.posed || posedOnFrame(k, s - stage.camU, stage.frameNo)) {
        cow.posed = true;
        pose.phase = cow.phase + elapsed * Math.PI * 2 * 1.9 * cow.rate;
        pose.speed = this.herdSpeed;
        pose.time = now;
        pose.wind = wind.strength.value;
        poseCow(cow.mesh, pose);
      }
      // Real shadows only where the shadow map reaches (the blob stays).
      cow.mesh.castShadow = shadows && stage.inShadowMap(s);
      stage.blob(s, x, 0.6, 1.0);
    }
    // Dust kicked up behind a running herd.
    if (herd.cows.length && now - herd.dustAt > HERD_DUST_EVERY && Math.abs(front - stage.camU) < HERD_DUST_NEAR) {
      herd.dustAt = now;
      const cow = herd.cows[Math.floor(Math.random() * herd.cows.length)];
      const x = herd.lo + ((cow.c + 0.5) * (herd.hi - herd.lo)) / herd.cols;
      stage.groundPuff(front + 2 + cow.r * HERD_ROW_GAP, x * onRoad + (1 - onRoad) * side * edge, 1.5, 0.9, 4);
    }
  }

  /// A tree for a hazard site, standing upright at the origin, in the
  /// region's kind and colours (the trunk is as long as the fallen tree).
  treeMesh(site) {
    const { stage } = this;
    const { a } = stage.track.regionMix(site.s);
    const h = hash(site.id * 17 + 3);
    const kind = a === SNOW ? "snowpine" : a === FOREST && h % 2 ? "pine" : "tree";
    const b = new MeshBuilder();
    OBJECTS[kind](b, 0, 0, 0, this.treeLength, (h % 628) / 100, stage.track.paletteAt(site.s).lin, h, 0);
    shadeFoot(b, 0, 0);
    const mesh = new THREE.Mesh(b.geometry(), stage.materials.scenery);
    mesh.receiveShadow = true;
    return mesh;
  }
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
