// A 2D canvas over the 3D view for everything flat: rising "+points" text,
// impact rings, dust puffs, spell effects around riders, stunned stars,
// weather and drafting streaks. Positions come from the 3D camera
// (`project`), sizes from its pixels-per-metre at that distance.

import { wrap, hash } from "./track.js";

const LEAF_COLORS = ["#c8782e", "#d9a23a", "#8a9a34", "#b4552a"];
// Spell effect bits, as in the shared `effect` module.
export const FX_SHIELD = 1;
export const FX_THUNDER = 2;
export const FX_WIND = 4;
export const FX_STUMBLE = 8;
export const FX_SLINGSHOT = 16;
export const FX_THUNDER_KICK = 32;
/// The slipstream's shape (copied from shared/src/tuning.rs, for drawing):
/// full within WAKE_CORE of the line, gone at WAKE_HALF_WIDTH sideways;
/// full from WAKE_FULL_FROM to WAKE_FULL_TO metres behind, gone at WAKE_MAX.
export const WAKE = { core: 0.4, halfWidth: 1.6, near: 0.3, fullFrom: 1, fullTo: 6, max: 12 };

export class Overlay {
  constructor(after) {
    this.canvas = document.createElement("canvas");
    this.canvas.id = "overlay";
    after.after(this.canvas);
    this.ctx = this.canvas.getContext("2d");
    this.particles = [];
  }

  /// `ratio`: canvas pixels per CSS pixel, as the 3D view's.
  resize(w, h, ratio) {
    this.w = w;
    this.h = h;
    this.canvas.width = Math.round(w * ratio);
    this.canvas.height = Math.round(h * ratio);
    this.ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  }

  clear() {
    this.ctx.clearRect(0, 0, this.w, this.h);
  }

  add(p) {
    this.particles.push({ age: 0, ...p });
  }

  /// Ages the particles and returns them with their screen positions.
  /// project(s, x, up) -> { sx, sy, scale, depth } or null.
  liveParticles(dt, project) {
    this.particles = this.particles.filter((p) => (p.age += dt) < p.life);
    const out = [];
    for (const p of this.particles) {
      const at = project(p.s, p.x, 0);
      if (at) out.push({ ...at, draw: () => this.particle(p, at) });
    }
    return out;
  }

  particle(p, { sx, sy, scale }) {
    const { ctx } = this;
    const t = p.age / p.life;
    if (p.type === "flash") {
      ctx.strokeStyle = `rgba(255, 255, 255, ${1 - t})`;
      ctx.lineWidth = Math.max(2, 0.12 * scale);
      ctx.beginPath();
      ctx.arc(sx, sy - 1.6 * scale, (0.3 + t * 1.6) * scale, 0, Math.PI * 2);
      ctx.stroke();
    } else if (p.type === "popup") {
      const size = Math.max(p.mine ? 18 : 12, Math.min(p.mine ? 34 : 22, (p.mine ? 0.75 : 0.5) * scale));
      ctx.save();
      ctx.globalAlpha = Math.min(1, (1 - t) * 2);
      ctx.font = `800 ${size}px system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.lineWidth = 3;
      ctx.strokeStyle = "rgba(0, 0, 0, 0.6)";
      ctx.fillStyle = p.mine ? "#ffd34d" : "#ffffff";
      const y = sy - (2.8 + t * 1.6) * scale;
      ctx.strokeText(p.text, sx, y);
      ctx.fillText(p.text, sx, y);
      ctx.restore();
    } else if (p.type === "blast") {
      // A Fire Rocket's fireball: a hot core, an orange ball, a smoke ring.
      const y = sy - 1.5 * scale;
      const r = (0.4 + t * 1.6) * scale;
      ctx.save();
      ctx.globalAlpha = 1 - t;
      const fire = ctx.createRadialGradient(sx, y, 0, sx, y, r);
      fire.addColorStop(0, "rgba(255, 250, 200, 1)");
      fire.addColorStop(0.35, "rgba(255, 170, 40, 0.95)");
      fire.addColorStop(1, "rgba(200, 60, 20, 0)");
      ctx.fillStyle = fire;
      ctx.beginPath();
      ctx.arc(sx, y, r, 0, Math.PI * 2);
      ctx.fill();
      ctx.strokeStyle = `rgba(90, 80, 70, ${0.6 * (1 - t)})`;
      ctx.lineWidth = Math.max(2, 0.25 * scale);
      ctx.beginPath();
      ctx.arc(sx, y, r * 1.25, 0, Math.PI * 2);
      ctx.stroke();
      ctx.restore();
    } else if (p.type === "smoke") {
      // A Fire Rocket's trail: grey puffs that grow and fade.
      ctx.fillStyle = `rgba(150, 140, 130, ${(1 - t) * 0.45})`;
      ctx.beginPath();
      ctx.arc(sx, sy - p.up * scale, (0.12 + t * 0.35) * scale, 0, Math.PI * 2);
      ctx.fill();
    } else if (p.type === "puff") {
      ctx.fillStyle = `rgba(222, 204, 168, ${(1 - t) * 0.7})`;
      for (let k = 0; k < 7; k++) {
        const ang = (k / 7) * Math.PI * 2;
        const r = (0.3 + t * 0.9) * p.size;
        ctx.beginPath();
        ctx.arc(sx + Math.cos(ang) * r * scale, sy - (0.3 + Math.abs(Math.sin(ang)) * r * 0.5 + t * 0.4) * scale,
          (0.3 + t * 0.4) * p.size * scale, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }

  /// A shimmering bubble around a shielded rider (sy: the rider's feet).
  shield(sx, sy, scale, now) {
    const { ctx } = this;
    const pulse = 1 + Math.sin(now * 6) * 0.03;
    ctx.save();
    const glow = ctx.createRadialGradient(sx, sy - 1.4 * scale, 0.3 * scale, sx, sy - 1.4 * scale, 1.5 * scale);
    glow.addColorStop(0, "rgba(140, 200, 255, 0.04)");
    glow.addColorStop(0.8, "rgba(140, 200, 255, 0.16)");
    glow.addColorStop(1, "rgba(170, 220, 255, 0.3)");
    ctx.fillStyle = glow;
    ctx.strokeStyle = "rgba(170, 220, 255, 0.85)";
    ctx.lineWidth = Math.max(1.5, 0.05 * scale);
    ctx.beginPath();
    ctx.ellipse(sx, sy - 1.4 * scale, 1.25 * scale * pulse, 1.55 * scale * pulse, 0, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();
    ctx.restore();
  }

  /// Little lightning bolts crackling around a rider with a Thunder Kick ready.
  sparks(sx, sy, scale, now) {
    const { ctx } = this;
    ctx.save();
    ctx.strokeStyle = "#ffe14d";
    ctx.lineWidth = Math.max(1, 0.05 * scale);
    ctx.lineJoin = "round";
    const flicker = Math.floor(now * 14);
    for (let k = 0; k < 3; k++) {
      const h = (hash(flicker * 3 + k) % 1000) / 1000;
      const side = k % 2 ? 1 : -1;
      let x = sx + side * (0.5 + h * 0.3) * scale;
      let y = sy - (0.9 + h * 1.4) * scale;
      ctx.beginPath();
      ctx.moveTo(x, y);
      for (let j = 0; j < 3; j++) {
        x += side * 0.12 * scale;
        y += (j % 2 ? -0.1 : 0.22) * scale;
        ctx.lineTo(x, y);
      }
      ctx.stroke();
    }
    ctx.restore();
  }

  /// Green gusts swirling around a rider in a Wind Gallop.
  windTrail(sx, sy, scale, now) {
    const { ctx } = this;
    ctx.save();
    ctx.strokeStyle = "rgba(150, 240, 170, 0.7)";
    ctx.lineWidth = Math.max(1, 0.06 * scale);
    ctx.lineCap = "round";
    for (let k = 0; k < 3; k++) {
      const u = (now * 2 + k / 3) % 1;
      const r = (0.4 + u * 0.6) * scale;
      ctx.globalAlpha = 1 - u;
      ctx.beginPath();
      ctx.arc(sx + (k - 1) * 0.6 * scale, sy - (0.6 + u * 0.8) * scale, r, Math.PI * 0.1, Math.PI * 0.9);
      ctx.stroke();
    }
    ctx.restore();
  }

  /// A rider slung out of a slipstream: gold gusts streaming off behind.
  slingshotGust(sx, sy, scale, now) {
    const { ctx } = this;
    ctx.save();
    ctx.strokeStyle = "rgba(255, 220, 120, 0.85)";
    ctx.lineWidth = Math.max(1.5, 0.08 * scale);
    ctx.lineCap = "round";
    for (let k = 0; k < 4; k++) {
      const u = (now * 3 + k / 4) % 1;
      const side = k % 2 ? 1 : -1;
      const x = sx + side * (0.5 + u * 0.9) * scale;
      const y = sy - (0.4 + (k >> 1) * 0.7) * scale + u * 0.6 * scale;
      ctx.globalAlpha = 1 - u;
      ctx.beginPath();
      ctx.moveTo(x, y);
      ctx.lineTo(x + side * 0.7 * scale, y + 0.25 * scale);
      ctx.stroke();
    }
    ctx.restore();
  }

  /// The air wake trailing a rider ahead: faint white streamers from them
  /// back toward us, `strength` 0-1 (how strongly it tows us; a hint when 0).
  /// `project(s, x, up)` gives screen positions.
  wakeStreamers(project, rider, strength, now) {
    const { ctx } = this;
    const alpha = 0.12 + 0.45 * strength;
    ctx.save();
    ctx.lineCap = "round";
    const lanes = [-0.7, -0.3, 0.3, 0.7];
    lanes.forEach((off, k) => {
      const up = 0.9 + 0.35 * (k % 2) + 0.25 * Math.abs(off);
      let last = null;
      for (let d = 0.6; d <= WAKE.max; d += 0.8) {
        const wobble = 0.12 * Math.sin(now * 5 + d * 0.9 + k * 1.7);
        const p = project(rider.s - d, rider.x + off * (1 + d / WAKE.max) + wobble, up + rider.height);
        if (p && last) {
          const fade = 1 - d / WAKE.max;
          ctx.strokeStyle = `rgba(235, 245, 255, ${(alpha * fade).toFixed(3)})`;
          ctx.lineWidth = Math.max(1, 0.05 * p.scale);
          ctx.beginPath();
          ctx.moveTo(last.sx, last.sy);
          ctx.lineTo(p.sx, p.sy);
          ctx.stroke();
        }
        last = p;
      }
    });
    ctx.restore();
  }

  /// A star with what unseating this rider is worth, above their head.
  bountyMark(sx, sy, scale, value) {
    const { ctx } = this;
    const size = Math.max(11, Math.min(22, 0.45 * scale));
    const y = sy - 3.5 * scale;
    ctx.save();
    ctx.font = `800 ${size}px system-ui, sans-serif`;
    ctx.textAlign = "center";
    ctx.lineWidth = 3;
    ctx.strokeStyle = "rgba(0, 0, 0, 0.6)";
    ctx.fillStyle = "#ffd34d";
    const text = `★ +${value}`;
    ctx.strokeText(text, sx, y);
    ctx.fillText(text, sx, y);
    ctx.restore();
  }

  /// A rider's name on a dark tag above their head, with a stripe in
  /// their shirt colour; `alpha` fades it out with distance.
  nameTag(sx, sy, scale, text, color, alpha) {
    const { ctx } = this;
    const size = Math.round(Math.max(10, Math.min(15, 0.3 * scale)));
    ctx.save();
    ctx.globalAlpha = alpha;
    ctx.font = `700 ${size}px system-ui, sans-serif`;
    const w = ctx.measureText(text).width + size;
    const h = size * 1.45;
    const x = sx - w / 2;
    const y = sy - 2.95 * scale - h;
    ctx.fillStyle = "rgba(20, 12, 6, 0.55)";
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, h / 2);
    ctx.fill();
    ctx.fillStyle = color;
    ctx.fillRect(x + h / 2 - 1, y + h - 3, w - h + 2, 2);
    ctx.fillStyle = "#fff7ea";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(text, sx, y + h / 2 - 1);
    ctx.restore();
  }

  /// A red target ring over the rider a held Fire Rocket would go at.
  reticle(sx, sy, scale, now) {
    const { ctx } = this;
    const y = sy - 1.4 * scale;
    const r = 1.1 * scale * (1 + Math.sin(now * 8) * 0.05);
    ctx.save();
    ctx.strokeStyle = "rgba(255, 70, 40, 0.9)";
    ctx.lineWidth = Math.max(2, 0.08 * scale);
    ctx.beginPath();
    ctx.arc(sx, y, r, 0, Math.PI * 2);
    ctx.stroke();
    for (let k = 0; k < 4; k++) {
      const a = now * 1.5 + (k * Math.PI) / 2;
      ctx.beginPath();
      ctx.moveTo(sx + Math.cos(a) * r * 0.7, y + Math.sin(a) * r * 0.7);
      ctx.lineTo(sx + Math.cos(a) * r * 1.3, y + Math.sin(a) * r * 1.3);
      ctx.stroke();
    }
    ctx.restore();
  }

  /// Little stars circling a stunned rider's head.
  stars(sx, sy, scale, phase) {
    const { ctx } = this;
    ctx.fillStyle = "#ffe066";
    for (let k = 0; k < 3; k++) {
      const a = phase * 2 + (k * Math.PI * 2) / 3;
      star(ctx, sx + Math.cos(a) * 0.35 * scale, sy - (0.65 + Math.sin(a) * 0.1) * scale, Math.max(2, 0.08 * scale));
    }
  }

  /// Streaks of air rushing past the screen edges: `amount` 0-1 sets how
  /// many and how fast; gold while boosted.
  speedLines(amount, boosted) {
    if (amount <= 0.02) return;
    const { ctx, w, h } = this;
    const t = performance.now() / 1000;
    const count = 4 + Math.round(amount * 14);
    ctx.save();
    ctx.strokeStyle = boosted
      ? `rgba(255, 214, 110, ${(0.25 + 0.35 * amount).toFixed(2)})`
      : `rgba(255, 255, 255, ${(0.15 + 0.3 * amount).toFixed(2)})`;
    ctx.lineWidth = 2;
    ctx.lineCap = "round";
    for (let k = 0; k < count; k++) {
      const side = k % 2 ? 1 : -1;
      const u = (t * (1.2 + amount) + k * 0.37) % 1; // 0 = near the middle, 1 = at the edge
      const y = h * (0.3 + 0.045 * Math.floor(k / 2)) + u * h * 0.1;
      const x = w / 2 + side * w * (0.18 + u * 0.32);
      const len = 20 + u * 60;
      ctx.beginPath();
      ctx.moveTo(x, y);
      ctx.lineTo(x + side * len, y + len * 0.25);
      ctx.stroke();
    }
    ctx.restore();
  }

  /// Falling snow, drifting leaves and rain, each 0-1 strong.
  weather(snow, leaves, rain, dt) {
    if (rain >= 0.02) this.rain(rain, dt);
    if (snow < 0.02 && leaves < 0.02) return;
    const { ctx, w, h } = this;
    if (!this.flakes) {
      this.flakes = Array.from({ length: 90 }, () => ({ x: Math.random(), y: Math.random(), z: Math.random() }));
      this.leaves = Array.from({ length: 14 }, (_, i) => ({
        x: Math.random(), y: Math.random(), z: Math.random(), spin: Math.random() * 6, color: LEAF_COLORS[i % 4],
      }));
    }
    const t = performance.now() / 1000;
    if (snow >= 0.02) {
      ctx.fillStyle = `rgba(255, 255, 255, ${(0.85 * snow).toFixed(2)})`;
      ctx.beginPath();
      for (const f of this.flakes) {
        f.y += dt * (0.06 + 0.14 * f.z);
        f.x += dt * 0.03 * Math.sin(t * 0.8 + f.z * 10);
        if (f.y > 1) {
          f.y -= 1;
          f.x = Math.random();
        }
        const r = 0.8 + 2.2 * f.z;
        const px = wrap(f.x, 1) * w;
        const py = f.y * h;
        ctx.moveTo(px + r, py);
        ctx.arc(px, py, r, 0, Math.PI * 2);
      }
      ctx.fill();
    }
    if (leaves >= 0.02) {
      ctx.save();
      ctx.globalAlpha = 0.9 * leaves;
      for (const l of this.leaves) {
        l.y += dt * (0.04 + 0.06 * l.z);
        l.x += dt * 0.06 * Math.sin(t * 1.3 + l.spin);
        l.spin += dt * (1.5 + l.z * 2);
        if (l.y > 1) {
          l.y -= 1;
          l.x = Math.random();
        }
        const size = 3 + 4 * l.z;
        ctx.fillStyle = l.color;
        ctx.beginPath();
        ctx.ellipse(wrap(l.x, 1) * w, l.y * h, size, size * Math.abs(Math.cos(l.spin)) * 0.5 + 1, l.spin, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();
    }
  }

  /// Rain: a grey veil and streaks slanting down past the camera.
  rain(amount, dt) {
    const { ctx, w, h } = this;
    if (!this.drops) this.drops = Array.from({ length: 140 }, () => ({ x: Math.random(), y: Math.random(), z: Math.random() }));
    ctx.save();
    ctx.fillStyle = `rgba(55, 65, 80, ${(0.22 * amount).toFixed(3)})`;
    ctx.fillRect(0, 0, w, h);
    ctx.strokeStyle = `rgba(210, 225, 240, ${(0.45 * amount).toFixed(2)})`;
    ctx.lineWidth = 1.2;
    ctx.beginPath();
    const count = Math.round(this.drops.length * amount);
    for (let k = 0; k < count; k++) {
      const d = this.drops[k];
      d.y += dt * (1.6 + 1.4 * d.z);
      d.x -= dt * 0.12;
      if (d.y > 1) {
        d.y -= 1;
        d.x = Math.random();
      }
      const len = 14 + 26 * d.z;
      const px = wrap(d.x, 1) * w;
      const py = d.y * h;
      ctx.moveTo(px, py);
      ctx.lineTo(px - len * 0.18, py + len);
    }
    ctx.stroke();
    ctx.restore();
  }
}

/// Whether a rider I could kick is on `side` (-1 left, +1 right) of me:
/// mounted, on the ground (riders in the air can't be kicked) and inside
/// the kick zone `[reach along the road, nearest, farthest sideways]`.
/// Used by the riding tips.
export function kickTargetOn(side, me, riders, [sideReach, sideMin, sideMax]) {
  if (!me.mounted) return false;
  return riders.some((r) => {
    if (r.id === me.id || !r.mounted || r.height !== 0) return false;
    const ds = r.s - me.s;
    const dx = (r.x - me.x) * side;
    return Math.abs(ds) <= sideReach && dx >= sideMin && dx <= sideMax;
  });
}

function star(ctx, x, y, r) {
  ctx.beginPath();
  for (let k = 0; k < 10; k++) {
    const a = (k * Math.PI) / 5 - Math.PI / 2;
    const rr = k % 2 ? r * 0.45 : r;
    ctx.lineTo(x + Math.cos(a) * rr, y + Math.sin(a) * rr);
  }
  ctx.fill();
}
