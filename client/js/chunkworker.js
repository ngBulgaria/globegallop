// The chunk worker (M25 D2): builds the world's chunks (chunks.js
// `ChunkBuilder`) away from the page's main thread, so building never holds
// up a frame. The page sends the road data it has fetched and how its road
// is laid out (`Track.state`); this lays out its own copy the same and sends
// back plain arrays (handed over, not copied), which the page wraps in
// three.js geometry. Answers carry the world (`gen`) and the road layout
// (`epoch`) they were built for, so the page can drop late ones.

import { Track } from "./track.js";
import { ChunkBuilder, chunkBuffers } from "./chunks.js";

/// The road data the page sent (RoadData's stretches, by index). A stretch
/// it didn't send is an error: the page then builds in the page.
class SentRoad {
  constructor({ chunkLen, segs }) {
    this.chunkLen = chunkLen;
    this.segs = segs;
    this.chunks = new Map();
  }

  indexOf(s) {
    return Math.floor(s / this.chunkLen);
  }

  chunk(k) {
    const c = this.chunks.get(k);
    if (!c) throw new Error(`stretch ${k} of the road wasn't sent`);
    return c;
  }
}

/// What the worker does, apart from the messages (Node tests use it too).
export class ChunkWorkerCore {
  /// A message from the page: { type: "world", gen, world } or { type:
  /// "build", gen, c, track (Track.state), roads (stretches), drop (stretch
  /// indices) }. Returns { answer, transfer } to post back, or null.
  handle(msg) {
    if (msg.type === "world") {
      this.road = new SentRoad(msg.world);
      const world = { ...msg.world, road: this.road };
      this.track = new Track(world);
      this.builder = new ChunkBuilder(this.track, world);
      return null;
    }
    const { gen, c } = msg;
    const epoch = msg.track.epoch;
    try {
      for (const k of msg.drop) {
        this.road.chunks.delete(k);
        this.builder.idx.delete(k);
      }
      for (const r of msg.roads) this.road.chunks.set(r.k, r);
      this.track.adopt(msg.track);
      const steps = this.builder.steps(c);
      let step;
      do step = steps.next();
      while (!step.done);
      return { answer: { gen, epoch, c, chunk: step.value }, transfer: chunkBuffers(step.value) };
    } catch (err) {
      return { answer: { gen, epoch, c, error: String(err?.stack ?? err) }, transfer: [] };
    }
  }
}

if (typeof WorkerGlobalScope !== "undefined" && globalThis instanceof WorkerGlobalScope) {
  const core = new ChunkWorkerCore();
  globalThis.onmessage = (e) => {
    const out = core.handle(e.data);
    if (out) globalThis.postMessage(out.answer, out.transfer);
  };
}
