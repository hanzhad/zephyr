import test from "node:test";
import assert from "node:assert/strict";

const ENTRY_URL = new URL("../src/index.ts", import.meta.url);
const MAX_FRAME_BYTES_EXPECTED = 64 * 1024;

function createFakeSocketController() {
  const sockets = [];
  const createSocket = (url) => {
    const sock = {
      url,
      readyState: 0,
      sent: [],
      closed: false,
      onopen: null,
      onclose: null,
      onmessage: null,
      onerror: null,
      send(data) {
        if (this.readyState !== 1) {
          throw new Error("socket is not open");
        }
        this.sent.push(data);
      },
      close() {
        this.closed = true;
        this.readyState = 3;
        if (this.onclose) this.onclose();
      },
      open() {
        this.readyState = 1;
        if (this.onopen) this.onopen();
      },
      receive(raw) {
        if (this.onmessage) this.onmessage({ data: raw });
      },
      disconnect() {
        this.readyState = 3;
        if (this.onclose) this.onclose();
      },
    };
    sockets.push(sock);
    return sock;
  };
  return { sockets, createSocket };
}

function createFakeScheduler() {
  const timers = [];
  let nextId = 1;
  return {
    timers,
    schedule(fn, delayMs) {
      const id = nextId++;
      timers.push({ id, fn, delayMs, cancelled: false, ran: false });
      return id;
    },
    cancelSchedule(id) {
      const entry = timers.find((t) => t.id === id);
      if (entry) entry.cancelled = true;
    },
    runNext() {
      const next = timers.find((t) => !t.cancelled && !t.ran);
      assert.ok(next, "expected a pending scheduled reconnect timer");
      next.ran = true;
      next.fn();
      return next;
    },
  };
}

test("exports MAX_FRAME_BYTES equal to 64 KiB", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(mod.MAX_FRAME_BYTES, MAX_FRAME_BYTES_EXPECTED);
});

test("encodeCommandFrame wraps ClientCommand in protocol v1 envelope", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.encodeCommandFrame, "function");

  const commands = [
    { HardwareKey: "Select" },
    { Play: { media_id: "movie-1", gen: 4 } },
    { Pause: { expected_gen: 4 } },
    { Seek: { expected_gen: 4, position_sec: 120 } },
    { AudioControl: { SetVolume: { level_pct: 55 } } },
    { AudioControl: { SetMute: { muted: true } } },
    { Resync: { since_rev: 9 } },
  ];

  for (const cmd of commands) {
    const raw = mod.encodeCommandFrame(cmd);
    assert.equal(typeof raw, "string");
    const parsed = JSON.parse(raw);
    assert.deepEqual(parsed, {
      protocol: { version: 1 },
      payload: cmd,
    });
  }
});

test("encodeCommandFrame rejects frames larger than 64 KiB in UTF-8 bytes", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.encodeCommandFrame, "function");

  const oversized = { Play: { media_id: "a".repeat(MAX_FRAME_BYTES_EXPECTED), gen: 1 } };
  assert.throws(() => mod.encodeCommandFrame(oversized));

  // Multi-byte UTF-8: fewer than 65536 JS UTF-16 code units, but > 65536 UTF-8 bytes.
  const multiByte = { Play: { media_id: "\u2603".repeat(25000), gen: 1 } };
  assert.ok(multiByte.Play.media_id.length < MAX_FRAME_BYTES_EXPECTED);
  assert.ok(Buffer.byteLength(JSON.stringify(multiByte), "utf8") > MAX_FRAME_BYTES_EXPECTED);
  assert.throws(() => mod.encodeCommandFrame(multiByte));
});

test("decodeEventFrame decodes valid protocol v1 CoreEvent envelopes", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.decodeEventFrame, "function");

  const events = [
    { Toast: { kind: "Error", message: "DRM unsupported: Widevine" } },
    {
      PlaybackState: {
        state_rev: 7,
        snapshot: {
          phase: "Playing",
          gen: 3,
          media_id: "ep-1",
          position_sec: 42,
        },
      },
    },
    {
      AudioState: {
        state_rev: 8,
        snapshot: {
          volume_pct: 70,
          muted: false,
          active_route: {
            kind: "Hdmi",
            device_id: "hdmi-0",
            label: "HDMI",
          },
          is_fallback: false,
        },
      },
    },
    { HardwareKey: "Home" },
  ];

  for (const ev of events) {
    const raw = JSON.stringify({ protocol: { version: 1 }, payload: ev });
    assert.deepEqual(mod.decodeEventFrame(raw), ev);
  }
});

test("decodeEventFrame rejects protocol v2 frames and > 64 KiB frames", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.decodeEventFrame, "function");

  const v2Frame = JSON.stringify({
    protocol: { version: 2 },
    payload: { Toast: { kind: "Info", message: "future" } },
  });
  assert.throws(() => mod.decodeEventFrame(v2Frame));

  const oversizedFrame = JSON.stringify({
    protocol: { version: 1 },
    payload: { Toast: { kind: "Info", message: "x".repeat(MAX_FRAME_BYTES_EXPECTED) } },
  });
  assert.ok(Buffer.byteLength(oversizedFrame, "utf8") > MAX_FRAME_BYTES_EXPECTED);
  assert.throws(() => mod.decodeEventFrame(oversizedFrame));

  assert.throws(() => mod.decodeEventFrame("{not-json"));
});

test("createWsKernelTransport sends v1 envelopes, ignores bad frames, and sends Resync on reconnect", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.createWsKernelTransport, "function");

  const fake = createFakeSocketController();
  const scheduler = createFakeScheduler();
  const transport = mod.createWsKernelTransport({
    url: "ws://localhost:8080/ws",
    createSocket: fake.createSocket,
    schedule: scheduler.schedule,
    cancelSchedule: scheduler.cancelSchedule,
    initialBackoffMs: 100,
    maxBackoffMs: 1000,
  });

  const received = [];
  const unsub = transport.subscribe((ev) => received.push(ev));

  assert.equal(fake.sockets.length, 1);
  const first = fake.sockets[0];
  first.open();

  await transport.send({ HardwareKey: "Up" });
  assert.deepEqual(JSON.parse(first.sent[0]), {
    protocol: { version: 1 },
    payload: { HardwareKey: "Up" },
  });

  // Valid state event advances state_rev to 11.
  first.receive(JSON.stringify({
    protocol: { version: 1 },
    payload: {
      PlaybackState: {
        state_rev: 11,
        snapshot: { phase: "Playing", gen: 2, media_id: "m-1", position_sec: 5 },
      },
    },
  }));

  // Protocol v2 frame must be rejected and not dispatched.
  first.receive(JSON.stringify({
    protocol: { version: 2 },
    payload: { Toast: { kind: "Info", message: "should-drop-v2" } },
  }));

  // Oversized frame must be rejected and not dispatched.
  first.receive(JSON.stringify({
    protocol: { version: 1 },
    payload: { Toast: { kind: "Info", message: "z".repeat(MAX_FRAME_BYTES_EXPECTED) } },
  }));

  assert.equal(received.length, 1);
  assert.equal(received[0].PlaybackState.state_rev, 11);

  // Disconnect triggers reconnect backoff and Resync with since_rev: 11.
  first.disconnect();
  const t1 = scheduler.runNext();
  assert.equal(t1.delayMs, 100);
  assert.equal(fake.sockets.length, 2);

  const second = fake.sockets[1];
  second.open();
  assert.ok(second.sent.length >= 1, "expected Resync frame on reconnect");
  assert.deepEqual(JSON.parse(second.sent[0]), {
    protocol: { version: 1 },
    payload: { Resync: { since_rev: 11 } },
  });

  unsub();
  if (typeof transport.dispose === "function") {
    transport.dispose();
  }
});

test("createWsKernelTransport applies bounded exponential reconnect backoff", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.createWsKernelTransport, "function");

  const fake = createFakeSocketController();
  const scheduler = createFakeScheduler();
  const transport = mod.createWsKernelTransport({
    url: "ws://localhost:8080/ws",
    createSocket: fake.createSocket,
    schedule: scheduler.schedule,
    cancelSchedule: scheduler.cancelSchedule,
    initialBackoffMs: 100,
    maxBackoffMs: 500,
  });

  const delays = [];
  for (let i = 0; i < 4; i += 1) {
    fake.sockets[fake.sockets.length - 1].disconnect();
    const timer = scheduler.runNext();
    delays.push(timer.delayMs);
  }

  assert.deepEqual(delays, [100, 200, 400, 500]);

  if (typeof transport.dispose === "function") {
    transport.dispose();
  }
});
