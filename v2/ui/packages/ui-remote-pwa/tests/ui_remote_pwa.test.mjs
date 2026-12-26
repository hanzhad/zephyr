import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createKernelClient } from "../../ui-kernel-client/src/index.ts";
import { createRemoteController } from "../src/index.ts";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");

function createFakeTransport() {
  const sent = [];
  const listeners = new Set();
  let unsubscribeCount = 0;

  return {
    sent,
    get listenerCount() {
      return listeners.size;
    },
    get unsubscribeCount() {
      return unsubscribeCount;
    },
    transport: {
      async send(command) {
        sent.push(command);
      },
      subscribe(listener) {
        listeners.add(listener);
        let active = true;
        return () => {
          if (!active) return;
          active = false;
          unsubscribeCount += 1;
          listeners.delete(listener);
        };
      },
    },
    emit(event) {
      for (const listener of [...listeners]) {
        listener(event);
      }
    },
  };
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

test("createRemoteController maps D-pad and navigation keys to HardwareKey ClientCommands", async () => {
  const fake = createFakeTransport();
  const client = createKernelClient(fake.transport);
  const controller = createRemoteController(client);

  const keys = ["Up", "Down", "Left", "Right", "Select", "Back", "Home"];
  for (const key of keys) {
    await controller.pressKey(key);
  }

  assert.deepEqual(
    fake.sent,
    keys.map((key) => ({ HardwareKey: key })),
  );

  controller.dispose();
  client.dispose();
});

test("createRemoteController maps playback actions to typed ClientCommands using active snapshot gen", async () => {
  const fake = createFakeTransport();
  const client = createKernelClient(fake.transport);
  const controller = createRemoteController(client);

  await controller.play("movie-42", 7);

  fake.emit({
    PlaybackState: {
      state_rev: 1,
      snapshot: {
        phase: "Playing",
        gen: 7,
        media_id: "movie-42",
        position_sec: 120,
      },
    },
  });

  await controller.pause();
  await controller.resume();
  await controller.seek(245);
  await controller.stop();

  assert.deepEqual(fake.sent, [
    { Play: { media_id: "movie-42", gen: 7 } },
    { Pause: { expected_gen: 7 } },
    { Resume: { expected_gen: 7 } },
    { Seek: { expected_gen: 7, position_sec: 245 } },
    { Stop: { expected_gen: 7 } },
  ]);

  controller.dispose();
  client.dispose();
});

test("createRemoteController maps volume and mute actions to AudioControl ClientCommands", async () => {
  const fake = createFakeTransport();
  const client = createKernelClient(fake.transport);
  const controller = createRemoteController(client);

  await controller.setVolume(65);
  await controller.setMute(true);
  await controller.toggleMute();

  fake.emit({
    AudioState: {
      state_rev: 1,
      snapshot: {
        volume_pct: 65,
        muted: true,
        active_route: {
          kind: "Hdmi",
          device_id: "hdmi-0",
          label: "TV HDMI",
        },
        is_fallback: false,
      },
    },
  });

  await controller.toggleMute();

  assert.deepEqual(fake.sent, [
    { AudioControl: { SetVolume: { level_pct: 65 } } },
    { AudioControl: { SetMute: { muted: true } } },
    { AudioControl: { SetMute: { muted: true } } },
    { AudioControl: { SetMute: { muted: false } } },
  ]);

  controller.dispose();
  client.dispose();
});

test("createRemoteController clamps setVolume level_pct to 0..100", async () => {
  const fake = createFakeTransport();
  const client = createKernelClient(fake.transport);
  const controller = createRemoteController(client);

  await controller.setVolume(-15);
  await controller.setVolume(140);

  assert.deepEqual(fake.sent, [
    { AudioControl: { SetVolume: { level_pct: 0 } } },
    { AudioControl: { SetVolume: { level_pct: 100 } } },
  ]);

  controller.dispose();
  client.dispose();
});

test("createRemoteController reflects playback, audio, toast, and search state updates", () => {
  const fake = createFakeTransport();
  const client = createKernelClient(fake.transport);
  const controller = createRemoteController(client);

  const updates = [];
  const unsubscribe = controller.subscribe((state) => {
    updates.push(state);
  });

  const initial = controller.getState();
  assert.equal(initial.playback.phase, "Idle");
  assert.equal(initial.playback.gen, 0);
  assert.equal(initial.audio.volume_pct, 100);
  assert.equal(initial.audio.muted, false);
  assert.equal(initial.searchQuery, "");

  fake.emit({
    PlaybackState: {
      state_rev: 2,
      snapshot: {
        phase: "Playing",
        gen: 3,
        media_id: "ep-10",
        position_sec: 42,
      },
    },
  });

  fake.emit({
    AudioState: {
      state_rev: 2,
      snapshot: {
        volume_pct: 40,
        muted: true,
        active_route: {
          kind: "Bluetooth",
          device_id: "bt-1",
          label: "Headphones",
        },
        is_fallback: false,
      },
    },
  });

  fake.emit({
    Toast: {
      kind: "AudioFallback",
      message: "Switched to HDMI",
    },
  });

  controller.setSearchQuery("matrix");

  const current = controller.getState();
  assert.deepEqual(current.playback, {
    phase: "Playing",
    gen: 3,
    media_id: "ep-10",
    position_sec: 42,
  });
  assert.deepEqual(current.audio, {
    volume_pct: 40,
    muted: true,
    active_route: {
      kind: "Bluetooth",
      device_id: "bt-1",
      label: "Headphones",
    },
    is_fallback: false,
  });
  assert.deepEqual(current.lastToast, {
    kind: "AudioFallback",
    message: "Switched to HDMI",
  });
  assert.equal(current.searchQuery, "matrix");
  assert.equal(updates.length, 4);

  unsubscribe();
  controller.setSearchQuery("dune");
  assert.equal(updates.length, 4, "unsubscribed listener must not receive further updates");

  controller.dispose();
  client.dispose();
});

test("createRemoteController cleans up client subscription and listeners on dispose()", () => {
  let activeSubscriptions = 0;
  let unsubCalls = 0;
  const wrappedClient = {
    send: async () => {},
    getPlaybackSnapshot: () => ({
      phase: "Idle",
      gen: 0,
      media_id: null,
      position_sec: 0,
    }),
    getAudioSnapshot: () => ({
      volume_pct: 100,
      muted: false,
      active_route: { kind: "Null", device_id: "", label: "None" },
      is_fallback: false,
    }),
    subscribe(listener) {
      activeSubscriptions += 1;
      let active = true;
      wrappedClient._emit = listener;
      return () => {
        if (!active) return;
        active = false;
        activeSubscriptions -= 1;
        unsubCalls += 1;
      };
    },
    _emit: () => {},
  };

  const controller = createRemoteController(wrappedClient);
  assert.equal(activeSubscriptions, 1);

  let notified = 0;
  controller.subscribe(() => {
    notified += 1;
  });

  controller.dispose();
  controller.dispose();

  assert.equal(activeSubscriptions, 0, "dispose() must unsubscribe from client");
  assert.equal(unsubCalls, 1, "dispose() must be idempotent");

  wrappedClient._emit({
    PlaybackState: {
      state_rev: 9,
      snapshot: {
        phase: "Playing",
        gen: 9,
        media_id: "after-dispose",
        position_sec: 1,
      },
    },
  });
  assert.equal(notified, 0, "listeners must not fire after dispose()");
});

test("ui-remote-pwa source and package.json avoid direct WebSocket globals and legacy prefix", () => {
  const targets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(targets.length > 0, "Expected files to scan in ui-remote-pwa");

  const forbidden = [
    { label: "legacy prefix", re: new RegExp("zep" + "hyr-") },
    { label: "direct WebSocket constructor", re: /\bnew\s+WebSocket\b/ },
    { label: "global WebSocket reference", re: /\b(globalThis|window|self)\.WebSocket\b/ },
  ];

  for (const file of targets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    for (const { label, re } of forbidden) {
      assert.ok(!re.test(text), `Forbidden ${label} found in ${rel}`);
    }
  }
});
