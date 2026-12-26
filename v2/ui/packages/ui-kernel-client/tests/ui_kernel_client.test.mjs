import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");
const ENTRY_URL = new URL("../src/index.ts", import.meta.url);

function stripComments(source) {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "");
}

function listFilesRecursive(dir) {
  if (!fs.existsSync(dir)) return [];
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...listFilesRecursive(full));
    } else if (entry.isFile()) {
      out.push(full);
    }
  }
  return out.sort();
}

function createMockTransport() {
  const sent = [];
  const listeners = new Set();
  let sendError = null;
  let unsubscribeCalls = 0;

  return {
    sent,
    get listenerCount() {
      return listeners.size;
    },
    get unsubscribeCalls() {
      return unsubscribeCalls;
    },
    setSendError(err) {
      sendError = err;
    },
    async send(command) {
      if (sendError) {
        throw sendError;
      }
      sent.push(command);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        unsubscribeCalls += 1;
        listeners.delete(listener);
      };
    },
    emit(event) {
      for (const listener of [...listeners]) {
        listener(event);
      }
    },
  };
}

async function loadCreateKernelClient() {
  const mod = await import(ENTRY_URL.href);
  assert.equal(
    typeof mod.createKernelClient,
    "function",
    "Expected ui-kernel-client src/index.ts to export createKernelClient(transport)",
  );
  return mod.createKernelClient;
}

test("createKernelClient sends typed ClientCommand payloads through transport", async () => {
  const createKernelClient = await loadCreateKernelClient();
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const commands = [
    { Play: { media_id: "movie-1", gen: 1 } },
    { Seek: { expected_gen: 1, position_sec: 42 } },
    { AudioControl: { SetVolume: { level_pct: 75 } } },
    { Resync: { since_rev: 3 } },
  ];

  for (const command of commands) {
    await client.send(command);
  }

  assert.deepEqual(transport.sent, commands);
});

test("createKernelClient dispatches incoming CoreEvent values to multiple subscribers", async () => {
  const createKernelClient = await loadCreateKernelClient();
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const receivedA = [];
  const receivedB = [];
  client.subscribe((event) => receivedA.push(event));
  client.subscribe((event) => receivedB.push(event));

  const events = [
    { Toast: { kind: "Info", message: "connected" } },
    {
      PlaybackState: {
        state_rev: 1,
        snapshot: {
          phase: "Playing",
          gen: 2,
          media_id: "movie-42",
          position_sec: 12,
        },
      },
    },
    { HardwareKey: "PlayPause" },
  ];

  for (const event of events) {
    transport.emit(event);
  }

  assert.deepEqual(receivedA, events);
  assert.deepEqual(receivedB, events);
});

test("createKernelClient handles unsubscribe cleanly and idempotently", async () => {
  const createKernelClient = await loadCreateKernelClient();
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const receivedA = [];
  const receivedB = [];
  const unsubA = client.subscribe((event) => receivedA.push(event));
  const unsubB = client.subscribe((event) => receivedB.push(event));

  const first = { Toast: { kind: "Info", message: "first" } };
  const second = { Toast: { kind: "Warning", message: "second" } };

  transport.emit(first);
  unsubA();
  unsubA();
  transport.emit(second);
  unsubB();

  assert.deepEqual(receivedA, [first]);
  assert.deepEqual(receivedB, [first, second]);
});

test("createKernelClient updates playback and audio snapshots from state events", async () => {
  const createKernelClient = await loadCreateKernelClient();
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const initialPlayback = client.getPlaybackSnapshot();
  const initialAudio = client.getAudioSnapshot();

  assert.equal(typeof initialPlayback.phase, "string");
  assert.equal(typeof initialPlayback.gen, "number");
  assert.equal(typeof initialPlayback.position_sec, "number");
  assert.equal(typeof initialAudio.volume_pct, "number");
  assert.equal(typeof initialAudio.muted, "boolean");
  assert.equal(typeof initialAudio.is_fallback, "boolean");
  assert.equal(typeof initialAudio.active_route, "object");

  const nextPlayback = {
    phase: "Playing",
    gen: 3,
    media_id: "channel-7",
    position_sec: 95,
  };
  const nextAudio = {
    volume_pct: 60,
    muted: false,
    active_route: {
      kind: "Hdmi",
      device_id: "hdmi-0",
      label: "HDMI Out",
    },
    is_fallback: false,
  };

  transport.emit({ PlaybackState: { state_rev: 1, snapshot: nextPlayback } });
  transport.emit({ AudioState: { state_rev: 2, snapshot: nextAudio } });

  assert.deepEqual(client.getPlaybackSnapshot(), nextPlayback);
  assert.deepEqual(client.getAudioSnapshot(), nextAudio);
});

test("createKernelClient propagates transport send errors and disconnects offline", async () => {
  const createKernelClient = await loadCreateKernelClient();
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  transport.setSendError(new Error("transport disconnected"));

  await assert.rejects(
    () => client.send({ Stop: { expected_gen: 1 } }),
    /transport disconnected/,
  );
});

test("ui-kernel-client uses no raw WebSocket globals and no legacy prefix", () => {
  const scanTargets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(scanTargets.length > 0, "Expected files to scan in ui-kernel-client");

  const forbiddenPrefix = "zeph" + "yr-";
  const rawWebSocketRe = new RegExp("\\bWeb" + "Socket\\b");

  for (const file of scanTargets) {
    const raw = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assert.ok(
      !raw.includes(forbiddenPrefix),
      `Forbidden legacy prefix found in ${rel}`,
    );
    const code = file.endsWith(".json") ? raw : stripComments(raw);
    assert.ok(
      !rawWebSocketRe.test(code),
      `Raw WebSocket global usage found in ${rel}`,
    );
  }
});
