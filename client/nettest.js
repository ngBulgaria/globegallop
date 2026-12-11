// Connection test: handshake, round-trip time, snapshot rate. Useful when the
// game misbehaves on some network or device.

import init, { protocol_version, encode_hello, encode_ping, decode_server_msg } from "./pkg/gallop_shared.js";

const $ = (id) => document.getElementById(id);

function show(id, text, cls = "") {
  const el = $(id);
  el.textContent = text;
  el.className = cls;
}

await init();
show("wasm", `loaded, protocol v${protocol_version()}`, "ok");

const wsUrl = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`;
let pingSeq = 0;
let pingTimer;
let snapshotCount = 0;
let snapshotTimer;
let last = null;

function connect() {
  const ws = new WebSocket(wsUrl);
  ws.binaryType = "arraybuffer";

  ws.onopen = () => {
    show("server", "connected, handshaking…");
    ws.send(encode_hello(undefined, undefined, "endless"));
  };

  ws.onmessage = (ev) => {
    const msg = decode_server_msg(new Uint8Array(ev.data));
    if (!msg) return;
    switch (msg.type) {
      case "Welcome":
        show("server", `connected (protocol v${msg.protocol})`, "ok");
        show("joined", `rider ${msg.rider_id} · world seed ${msg.world_seed} · endless road · ${msg.tick_rate} Hz`);
        pingTimer = setInterval(() => ws.send(encode_ping(++pingSeq, performance.now())), 1000);
        snapshotTimer = setInterval(() => {
          show("snapshots", last ? `${snapshotCount}/s · tick ${last.tick} · ${last.riders} riders in view · ${last.players} players online` : "none yet");
          snapshotCount = 0;
        }, 1000);
        break;
      case "ServerFull":
        show("server", "server full", "bad");
        break;
      case "UpdateRequired":
        show("server", `update required (server v${msg.server_protocol})`, "bad");
        break;
      case "Snapshot":
        snapshotCount++;
        last = msg;
        break;
      case "Pong":
        show("ping", `${(performance.now() - msg.client_time_ms).toFixed(1)} ms (#${msg.seq})`);
        break;
    }
  };

  ws.onclose = () => {
    clearInterval(pingTimer);
    clearInterval(snapshotTimer);
    show("server", "disconnected, retrying in 2 s", "bad");
    setTimeout(connect, 2000);
  };
}

connect();
