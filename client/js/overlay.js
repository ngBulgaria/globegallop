// A 2D canvas over the 3D view for everything flat: rising "+points" text,
// impact rings, gusts around riders, stunned stars, names and drafting
// streaks. (What has a place in the world is drawn there: effects.js,
// downfall.js.) Positions come from the 3D camera
// (`project`), sizes from its pixels-per-metre at that distance.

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

const TAGS_KEPT = 100; // name tags drawn and kept for the next frames (one for each size)

export class Overlay {
  constructor(after) {
    this.canvas = document.createElement("canvas");
    this.canvas.id = "overlay";
    after.after(this.canvas);
    this.ctx = this.canvas.getContext("2d");
    this.particles = [];
    this.tags = new Map(); // name tags as little pictures (`tag`)
  }

  /// `ratio`: canvas pixels per CSS pixel, as the 3D view's.
  resize(w, h, ratio) {
    this.w = w;
    this.h = h;
    this.canvas.width = Math.round(w * ratio);
    this.canvas.height = Math.round(h * ratio);
    this.ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    // At least two pixels a pixel, so a tag between two pixels stays crisp.
    this.tagRatio = Math.max(2, ratio);
    this.tags.clear();
  }

  clear() {
    this.ctx.clearRect(0, 0, this.w, this.h);
  }

  add(p) {
    this.particles.push({ age: 0, ...p });
  }

  /// Ages the particles by `dt` s; those past their life go (in place:
  /// no new list each frame).
  age(dt) {
    const list = this.particles;
    let n = 0;
    for (const p of list) if ((p.age += dt) < p.life) list[n++] = p;
    list.length = n;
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
    }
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
  /// `project(s, x, up, out)` gives screen positions.
  wakeStreamers(project, rider, strength, now) {
    const points = (this.wakePoints ??= [{}, {}]); // this one and the last (reused)
    const { ctx } = this;
    const alpha = 0.12 + 0.45 * strength;
    ctx.save();
    ctx.lineCap = "round";
    const lanes = [-0.7, -0.3, 0.3, 0.7];
    lanes.forEach((off, k) => {
      const up = 0.9 + 0.35 * (k % 2) + 0.25 * Math.abs(off);
      let last = null;
      for (let d = 0.6, i = 0; d <= WAKE.max; d += 0.8, i++) {
        const wobble = 0.12 * Math.sin(now * 5 + d * 0.9 + k * 1.7);
        const p = project(rider.s - d, rider.x + off * (1 + d / WAKE.max) + wobble, up + rider.height, points[i % 2]);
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
    const { canvas, w, h } = this.tag(text, color, Math.round(Math.max(10, Math.min(15, 0.3 * scale))));
    ctx.globalAlpha = alpha;
    ctx.drawImage(canvas, sx - w / 2, sy - 2.95 * scale - h, canvas.width / this.tagRatio, canvas.height / this.tagRatio);
    ctx.globalAlpha = 1;
  }

  /// The tag for a name in letters of `size` px, drawn once and kept (M48 C):
  /// { canvas, w, h (px on the screen) }.
  tag(text, color, size) {
    const key = `${size} ${color} ${text}`;
    const kept = this.tags.get(key);
    if (kept) return kept;
    if (this.tags.size >= TAGS_KEPT) this.tags.clear();
    const font = `700 ${size}px system-ui, sans-serif`;
    this.ctx.save();
    this.ctx.font = font;
    const w = this.ctx.measureText(text).width + size;
    this.ctx.restore();
    const h = size * 1.45;
    const canvas = document.createElement("canvas");
    canvas.width = Math.ceil(w * this.tagRatio);
    canvas.height = Math.ceil(h * this.tagRatio);
    const ctx = canvas.getContext("2d");
    ctx.scale(this.tagRatio, this.tagRatio);
    ctx.fillStyle = "rgba(20, 12, 6, 0.55)";
    ctx.beginPath();
    ctx.roundRect(0, 0, w, h, h / 2);
    ctx.fill();
    ctx.fillStyle = color;
    ctx.fillRect(h / 2 - 1, h - 3, w - h + 2, 2);
    ctx.fillStyle = "#fff7ea";
    ctx.font = font;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(text, w / 2, h / 2 - 1);
    const tag = { canvas, w, h };
    this.tags.set(key, tag);
    return tag;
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
}

/// Whether a rider I could kick is on `side` (-1 left, +1 right) of me:
/// mounted, on the ground (riders in the air can't be kicked) and inside
/// the kick zone `[farthest behind me, farthest ahead, nearest, farthest sideways]`.
/// Used by the riding tips.
export function kickTargetOn(side, me, riders, [behind, ahead, sideMin, sideMax]) {
  if (!me.mounted) return false;
  return riders.some((r) => {
    if (r.id === me.id || !r.mounted || r.height !== 0) return false;
    const ds = r.s - me.s;
    const dx = (r.x - me.x) * side;
    return ds >= -behind && ds <= ahead && dx >= sideMin && dx <= sideMax;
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
