// Billboard art (M16 C): what the boards beside the road show. One canvas
// texture for every board: the logo and "globegallop.fun", and for 60 s after
// you pass a 10 km milestone, your name and the milestone. Only you see your
// boards change. Placement comes from the shared world (slot numbers are
// stable, for paid ads later: an ad would get its own texture for its slots).

import * as THREE from "../vendor/three/three.module.js";

const W = 1024;
const H = 512;
/// How long the boards show your milestone, ms.
const MILESTONE_MS = 60_000;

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

  /// The logo on the left, "globegallop.fun" on the right.
  drawBrand(g) {
    const bg = g.createLinearGradient(0, 0, 0, H);
    bg.addColorStop(0, "#173f73");
    bg.addColorStop(1, "#0b2140");
    g.fillStyle = bg;
    g.fillRect(0, 0, W, H);
    frame(g);
    this.drawLogo(g, 40, 56, 400);
    g.textBaseline = "middle";
    const name = "globegallop";
    const tld = ".fun";
    const size = fit(g, name + tld, 540, 120, 800);
    const total = g.measureText(name + tld).width;
    const x = 450 + (540 - total) / 2;
    g.fillStyle = "#ffffff";
    g.fillText(name, x, H / 2 - 20);
    g.fillStyle = "#f2a541";
    g.fillText(tld, x + g.measureText(name).width, H / 2 - 20);
    g.font = `600 ${Math.round(size * 0.32)}px system-ui, sans-serif`;
    g.fillStyle = "rgba(255,255,255,0.75)";
    g.textAlign = "center";
    g.fillText("ride around the world", 450 + 270, H / 2 + size * 0.62);
    g.textAlign = "left";
  }

  /// Gold board: your name over the milestone, the logo small in a corner.
  drawMilestone(g, { km, name }) {
    const bg = g.createLinearGradient(0, 0, 0, H);
    bg.addColorStop(0, "#ffd36b");
    bg.addColorStop(1, "#f2a541");
    g.fillStyle = bg;
    g.fillRect(0, 0, W, H);
    frame(g);
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.fillStyle = "#3a2208";
    fit(g, name || "Milestone!", 760, 90, 700);
    g.fillText(name || "Milestone!", W / 2, 120);
    g.fillStyle = "#1b1410";
    fit(g, `${km.toLocaleString("en")} km`, 860, 220, 900);
    g.fillText(`${km.toLocaleString("en")} km`, W / 2, 300);
    this.drawLogo(g, W - 130, H - 130, 100);
    g.font = "700 34px system-ui, sans-serif";
    g.fillStyle = "#3a2208";
    g.textAlign = "left";
    g.fillText("globegallop.fun", 40, H - 60);
  }
}

/// A light inner border, so boards read as boards from far away.
function frame(g) {
  g.strokeStyle = "rgba(255,255,255,0.55)";
  g.lineWidth = 10;
  g.strokeRect(14, 14, W - 28, H - 28);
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
