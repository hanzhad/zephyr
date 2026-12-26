import test from "node:test";
import assert from "node:assert/strict";

import { createUiSimulator } from "../src/index.ts";

const VIEWPORT = { width: 1920, height: 1080, surface_epoch: 1 };

function createRejectingTransport(rejectionError) {
  const sent = [];
  const listeners = new Map();
  let nextListenerId = 1;

  return {
    sent,
    send(command) {
      sent.push(command);
      return Promise.reject(rejectionError);
    },
    subscribe(listener) {
      const id = nextListenerId++;
      listeners.set(id, listener);
      return () => {
        listeners.delete(id);
      };
    },
    emit(event) {
      for (const listener of [...listeners.values()]) {
        listener(event);
      }
    },
  };
}

async function flushMicrotasks() {
  for (let i = 0; i < 5; i++) {
    await Promise.resolve();
  }
}

test("dispatchKey catches rejected transport send without unhandledRejection and records error", async () => {
  const expectedError = new Error("transport send failed");
  const transport = createRejectingTransport(expectedError);
  const observedErrors = [];
  const unhandled = [];

  const onUnhandled = (reason) => {
    unhandled.push(reason);
  };
  process.on("unhandledRejection", onUnhandled);

  const sim = createUiSimulator({
    viewport: VIEWPORT,
    transport,
    onError: (err) => {
      observedErrors.push(err);
    },
  });

  try {
    transport.emit({
      PlaybackState: {
        state_rev: 1,
        snapshot: {
          phase: "Playing",
          gen: 7,
          media_id: "m1",
          position_sec: 10,
        },
      },
    });

    sim.mountScreen("Player");
    const result = sim.dispatchKey("Back");
    assert.deepEqual(result.command, { Stop: { expected_gen: 7 } });

    await flushMicrotasks();

    assert.equal(unhandled.length, 0, "Expected zero unhandledRejection events");
    assert.deepEqual(transport.sent, [{ Stop: { expected_gen: 7 } }]);
    assert.equal(sim.getLastError(), expectedError);
    assert.deepEqual(observedErrors, [expectedError]);
  } finally {
    process.off("unhandledRejection", onUnhandled);
    sim.dispose();
  }
});

test("dispatchKey handles rejected transport send safely when onError is omitted", async () => {
  const expectedError = new Error("offline send failure");
  const transport = createRejectingTransport(expectedError);
  const unhandled = [];

  const onUnhandled = (reason) => {
    unhandled.push(reason);
  };
  process.on("unhandledRejection", onUnhandled);

  const sim = createUiSimulator({
    viewport: VIEWPORT,
    transport,
  });

  try {
    transport.emit({
      PlaybackState: {
        state_rev: 1,
        snapshot: {
          phase: "Playing",
          gen: 12,
          media_id: "m2",
          position_sec: 5,
        },
      },
    });

    sim.mountScreen("Player");
    const result = sim.dispatchKey("Back");
    assert.deepEqual(result.command, { Stop: { expected_gen: 12 } });

    await flushMicrotasks();

    assert.equal(unhandled.length, 0, "Expected zero unhandledRejection events");
    assert.equal(sim.getLastError(), expectedError);
  } finally {
    process.off("unhandledRejection", onUnhandled);
    sim.dispose();
  }
});
