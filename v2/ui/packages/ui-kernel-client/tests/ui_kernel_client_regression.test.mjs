import test from "node:test";
import assert from "node:assert/strict";

const ENTRY_URL = new URL("../src/index.ts", import.meta.url);

function createMockTransport() {
  const listeners = new Set();
  let unsubscribeCalls = 0;

  return {
    get listenerCount() {
      return listeners.size;
    },
    get unsubscribeCalls() {
      return unsubscribeCalls;
    },
    async send() {},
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

test("ignores PlaybackState and AudioState events with lower state_rev", async () => {
  const { createKernelClient } = await import(ENTRY_URL.href);
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const seen = [];
  client.subscribe((event) => seen.push(event));

  const playbackRev5 = {
    phase: "Playing",
    gen: 2,
    media_id: "movie-5",
    position_sec: 50,
  };
  const playbackRev3 = {
    phase: "Paused",
    gen: 1,
    media_id: "movie-3",
    position_sec: 10,
  };
  const playbackRev6 = {
    phase: "Playing",
    gen: 2,
    media_id: "movie-5",
    position_sec: 60,
  };

  const audioRev4 = {
    volume_pct: 80,
    muted: false,
    active_route: {
      kind: "Hdmi",
      device_id: "hdmi-0",
      label: "HDMI Out",
    },
    is_fallback: false,
  };
  const audioRev2 = {
    volume_pct: 20,
    muted: true,
    active_route: {
      kind: "Null",
      device_id: "",
      label: "None",
    },
    is_fallback: true,
  };

  transport.emit({ PlaybackState: { state_rev: 5, snapshot: playbackRev5 } });
  transport.emit({ PlaybackState: { state_rev: 3, snapshot: playbackRev3 } });
  transport.emit({ AudioState: { state_rev: 4, snapshot: audioRev4 } });
  transport.emit({ AudioState: { state_rev: 2, snapshot: audioRev2 } });
  transport.emit({ PlaybackState: { state_rev: 6, snapshot: playbackRev6 } });

  assert.deepEqual(client.getPlaybackSnapshot(), playbackRev6);
  assert.deepEqual(client.getAudioSnapshot(), audioRev4);
  assert.equal(seen.length, 3);
  assert.deepEqual(seen, [
    { PlaybackState: { state_rev: 5, snapshot: playbackRev5 } },
    { AudioState: { state_rev: 4, snapshot: audioRev4 } },
    { PlaybackState: { state_rev: 6, snapshot: playbackRev6 } },
  ]);
});

test("accepts initial state_rev 0 and equal state_rev updates", async () => {
  const { createKernelClient } = await import(ENTRY_URL.href);
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const pb0 = {
    phase: "Paused",
    gen: 0,
    media_id: "clip-0",
    position_sec: 0,
  };
  const pb0Again = {
    phase: "Playing",
    gen: 0,
    media_id: "clip-0",
    position_sec: 5,
  };

  transport.emit({ PlaybackState: { state_rev: 0, snapshot: pb0 } });
  assert.deepEqual(client.getPlaybackSnapshot(), pb0);

  transport.emit({ PlaybackState: { state_rev: 0, snapshot: pb0Again } });
  assert.deepEqual(client.getPlaybackSnapshot(), pb0Again);
});

test("dispose unsubscribes from transport idempotently and clears listeners", async () => {
  const { createKernelClient } = await import(ENTRY_URL.href);
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const seen = [];
  client.subscribe((event) => seen.push(event));

  assert.equal(transport.listenerCount, 1);
  assert.equal(transport.unsubscribeCalls, 0);

  client.dispose();
  client.dispose();

  assert.equal(transport.listenerCount, 0);
  assert.equal(transport.unsubscribeCalls, 1);

  transport.emit({ Toast: { kind: "Info", message: "after-dispose" } });
  const lateUnsub = client.subscribe((event) => seen.push(event));
  lateUnsub();
  assert.deepEqual(seen, []);
});

test("duplicate listener registrations unsubscribe independently", async () => {
  const { createKernelClient } = await import(ENTRY_URL.href);
  const transport = createMockTransport();
  const client = createKernelClient(transport);

  const seen = [];
  const listener = (event) => seen.push(event.Toast.message);

  const unsub1 = client.subscribe(listener);
  const unsub2 = client.subscribe(listener);

  transport.emit({ Toast: { kind: "Info", message: "both" } });
  assert.deepEqual(seen, ["both", "both"]);

  unsub1();
  unsub1();
  transport.emit({ Toast: { kind: "Info", message: "only-second" } });
  assert.deepEqual(seen, ["both", "both", "only-second"]);

  unsub2();
  transport.emit({ Toast: { kind: "Info", message: "none" } });
  assert.deepEqual(seen, ["both", "both", "only-second"]);
});
