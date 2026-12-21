// Billboard art (M16 C): what the boards beside the road show. One canvas
// texture for every board: the logo and "globegallop.fun", and for 60 s after
// you pass a 10 km milestone, your name and the milestone. Only you see your
// boards change. Placement comes from the shared world (slot numbers are
// stable, for paid ads later: an ad would get its own texture for its slots).

import * as THREE from "../vendor/three/three.module.js";

// 8:3, the face's shape (chunks.js BOARD), sharp up close.
const W = 2048;
const H = 768;
/// How long the boards show your milestone, ms.
const MILESTONE_MS = 60_000;
const NAVY = "#0b2140";
const GOLD = "#f2a541";

export class BillboardArt {
  constructor(aniso = 1) {
    this.canvas = document.createElement("canvas");
    this.canvas.width = W;
    this.canvas.height = H;
    this.texture = new THREE.CanvasTexture(this.canvas);
    this.texture.colorSpace = THREE.SRGBColorSpace;
    this.texture.anisotropy = aniso;
    this.milestone = null; // { km, name, until }
    this.logo = new Image();
    this.logo.onload = () => this.redraw();
    this.logo.src = "icons/logo.svg";
    this.redraw();
  }

  /// Shows "name · N km" on every board for a minute.
  showMilestone(km, name, now) {
    this.milestone = { km, name, until: now + MILESTONE_MS };
    this.redraw();
  }

  /// Back to the logo once the milestone has had its minute.
  update(now) {
    if (this.milestone && now > this.milestone.until) {
      this.milestone = null;
      this.redraw();
    }
  }

  redraw() {
    const g = this.canvas.getContext("2d");
    if (this.milestone) this.drawMilestone(g, this.milestone);
    else this.drawBrand(g);
    this.texture.needsUpdate = true;
  }

  drawLogo(g, x, y, size) {
    if (this.logo.complete && this.logo.naturalWidth > 0) g.drawImage(this.logo, x, y, size, size);
  }

  /// White with a gold frame, so it reads from far away: the logo on the
  /// left, "globegallop.fun" big on the right in navy and gold.
  drawBrand(g) {
    g.fillStyle = "#ffffff";
    g.fillRect(0, 0, W, H);
    frame(g, GOLD);
    this.drawLogo(g, 70, 84, 600);
    const left = 720;
    const room = W - left - 80;
    g.textBaseline = "middle";
    g.textAlign = "left";
    const name = "globegallop";
    const tld = ".fun";
    const size = fit(g, name + tld, room, 300, 900);
    const x = left + (room - g.measureText(name + tld).width) / 2;
    const y = H / 2 - 40;
    g.fillStyle = NAVY;
    g.fillText(name, x, y);
    g.fillStyle = GOLD;
    g.fillText(tld, x + g.measureText(name).width, y);
    g.font = `700 ${Math.round(size * 0.36)}px system-ui, sans-serif`;
    g.fillStyle = NAVY;
    g.textAlign = "center";
    g.fillText("ride around the world", left + room / 2, y + size * 0.85);
    g.textAlign = "left";
  }

  /// Gold board: your name over the milestone, the logo small in a corner.
  drawMilestone(g, { km, name }) {
    const bg = g.createLinearGradient(0, 0, 0, H);
    bg.addColorStop(0, "#ffd36b");
    bg.addColorStop(1, GOLD);
    g.fillStyle = bg;
    g.fillRect(0, 0, W, H);
    frame(g, NAVY);
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.fillStyle = "#3a2208";
    fit(g, name || "Milestone!", 1500, 170, 800);
    g.fillText(name || "Milestone!", W / 2, 180);
    g.fillStyle = "#1b1410";
    const kmText = `${km.toLocaleString("en")} km`;
    fit(g, kmText, 1700, 340, 900);
    g.fillText(kmText, W / 2, 450);
    this.drawLogo(g, W - 230, H - 230, 170);
    g.font = "800 64px system-ui, sans-serif";
    g.fillStyle = "#3a2208";
    g.textAlign = "left";
    g.fillText("globegallop.fun", 80, H - 100);
  }
}

/// A thick border in `color`, so boards read as boards from far away.
function frame(g, color) {
  g.strokeStyle = color;
  g.lineWidth = 44;
  g.strokeRect(22, 22, W - 44, H - 44);
}

/// Sets the largest bold font up to `max` px at which `text` fits `width`;
/// returns the size.
function fit(g, text, width, max, weight) {
  let size = max;
  for (;;) {
    g.font = `${weight} ${size}px system-ui, sans-serif`;
    if (size <= 20 || g.measureText(text).width <= width) return size;
    size -= 4;
  }
}
