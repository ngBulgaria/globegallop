// Small charts for airace.fun's record pages (M30 E2), drawn as SVG by hand
// (no library): one series each, in the site's gold, on the dark page; thin
// lines, round points, quiet axes, a tooltip on every mark (its <title>),
// and the same numbers in words beside every chart.

const NS = "http://www.w3.org/2000/svg";
const W = 600;
const H = 200;
const PAD = { left: 40, right: 12, top: 12, bottom: 24 };
const GOLD = "#f2a541";
const INK = "rgba(255, 247, 234, 0.6)";
const GRID = "rgba(255, 255, 255, 0.08)";

function el(name, attrs = {}, text) {
  const e = document.createElementNS(NS, name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  if (text !== undefined) e.textContent = text;
  return e;
}

function frame(label) {
  const svg = el("svg", { viewBox: `0 0 ${W} ${H}`, class: "chart", role: "img", "aria-label": label });
  return svg;
}

/// `value` within [lo, hi] onto [a, b].
const scale = (value, lo, hi, a, b) => (hi === lo ? (a + b) / 2 : a + ((value - lo) / (hi - lo)) * (b - a));

function axisLabel(svg, x, y, text, anchor = "end") {
  svg.append(el("text", { x, y, fill: INK, "font-size": 11, "text-anchor": anchor, "dominant-baseline": "middle" }, text));
}

function gridLine(svg, y) {
  svg.append(el("line", { x1: PAD.left, x2: W - PAD.right, y1: y, y2: y, stroke: GRID, "stroke-width": 1 }));
}

/// Places race by race (oldest first): 1st at the top, 12th at the bottom,
/// the top 3 shaded. `points`: [{ place, tip }].
export function placesChart(points, label) {
  const svg = frame(label);
  const top = PAD.top;
  const bottom = H - PAD.bottom;
  const y = (place) => scale(place, 1, 12, top, bottom);
  const x = (i) => scale(i, 0, Math.max(1, points.length - 1), PAD.left + 6, W - PAD.right - 6);
  svg.append(el("rect", {
    x: PAD.left, y: top - 4, width: W - PAD.left - PAD.right, height: y(3) - top + 8,
    fill: "rgba(242, 165, 65, 0.08)", rx: 4,
  }));
  for (const place of [1, 3, 6, 9, 12]) {
    gridLine(svg, y(place));
    axisLabel(svg, PAD.left - 8, y(place), ordinal(place));
  }
  if (points.length > 1) {
    const d = points.map((p, i) => `${i ? "L" : "M"}${x(i).toFixed(1)} ${y(p.place).toFixed(1)}`).join(" ");
    svg.append(el("path", { d, fill: "none", stroke: GOLD, "stroke-width": 2, "stroke-linejoin": "round", opacity: 0.6 }));
  }
  points.forEach((p, i) => {
    const g = el("g", { class: "mark" });
    g.append(el("title", {}, p.tip));
    // A bigger target than the point, for fingers.
    g.append(el("circle", { cx: x(i), cy: y(p.place), r: 10, fill: "transparent" }));
    g.append(el("circle", { cx: x(i), cy: y(p.place), r: 4, fill: GOLD, stroke: "#1e130a", "stroke-width": 2 }));
    svg.append(g);
  });
  axisLabel(svg, PAD.left, H - 8, "earlier", "start");
  axisLabel(svg, W - PAD.right, H - 8, "latest", "end");
  return svg;
}

/// Profit bet by bet (cumulative, oldest first), with the zero line.
/// `points`: [{ profit, tip }].
export function profitChart(points, label) {
  const svg = frame(label);
  const values = points.map((p) => p.profit);
  const lo = Math.min(0, ...values);
  const hi = Math.max(0, ...values);
  const pad = Math.max(10, (hi - lo) * 0.08);
  const y = (v) => scale(v, lo - pad, hi + pad, H - PAD.bottom, PAD.top);
  const x = (i) => scale(i, 0, Math.max(1, points.length - 1), PAD.left + 4, W - PAD.right - 4);
  for (const v of new Set([lo, 0, hi])) {
    gridLine(svg, y(v));
    axisLabel(svg, PAD.left - 8, y(v), short(v));
  }
  svg.append(el("line", {
    x1: PAD.left, x2: W - PAD.right, y1: y(0), y2: y(0), stroke: "rgba(255, 255, 255, 0.35)", "stroke-width": 1,
  }));
  if (points.length > 1) {
    const d = points.map((p, i) => `${i ? "L" : "M"}${x(i).toFixed(1)} ${y(p.profit).toFixed(1)}`).join(" ");
    svg.append(el("path", { d, fill: "none", stroke: GOLD, "stroke-width": 2, "stroke-linejoin": "round" }));
  }
  // Every point can be hovered; only the last is drawn (a line of hundreds of dots is noise).
  points.forEach((p, i) => {
    const g = el("g", { class: "mark" });
    g.append(el("title", {}, p.tip));
    g.append(el("circle", { cx: x(i), cy: y(p.profit), r: 8, fill: "transparent" }));
    if (i === points.length - 1) g.append(el("circle", { cx: x(i), cy: y(p.profit), r: 4, fill: GOLD, stroke: "#1e130a", "stroke-width": 2 }));
    svg.append(g);
  });
  axisLabel(svg, PAD.left, H - 8, "first bet", "start");
  axisLabel(svg, W - PAD.right, H - 8, "latest", "end");
  return svg;
}

/// Bars: the share of each kind's bets that came in, labelled in words.
/// `rows`: [{ label, share (0-1), text }].
export function shareBars(rows, label) {
  const row = 34;
  const height = rows.length * row + 8;
  const svg = el("svg", { viewBox: `0 0 ${W} ${height}`, class: "chart", role: "img", "aria-label": label });
  const left = 120;
  const right = W - 150;
  rows.forEach((r, i) => {
    const cy = 8 + i * row + row / 2;
    const g = el("g", { class: "mark" });
    g.append(el("title", {}, `${r.label}: ${r.text}`));
    axisLabel(g, left - 10, cy, r.label);
    g.append(el("rect", { x: left, y: cy - 7, width: right - left, height: 14, rx: 4, fill: GRID }));
    const w = Math.max(r.share > 0 ? 8 : 0, (right - left) * r.share);
    if (w) g.append(el("rect", { x: left, y: cy - 7, width: w, height: 14, rx: 4, fill: GOLD }));
    g.append(el("text", { x: right + 10, y: cy, fill: "#fff7ea", "font-size": 12, "dominant-baseline": "middle" }, r.text));
    svg.append(g);
  });
  return svg;
}

/// "1st", "2nd", "3rd", "12th".
export function ordinal(n) {
  const tens = n % 100;
  if (tens >= 11 && tens <= 13) return `${n}th`;
  return `${n}${{ 1: "st", 2: "nd", 3: "rd" }[n % 10] ?? "th"}`;
}

/// "1.2k", "-350", "0".
function short(v) {
  const a = Math.abs(v);
  const sign = v < 0 ? "-" : "";
  if (a >= 10_000) return `${sign}${Math.round(a / 1000)}k`;
  if (a >= 1000) return `${sign}${(a / 1000).toFixed(1)}k`;
  return `${sign}${Math.round(a)}`;
}
