import test from "node:test";
import assert from "node:assert/strict";

import { createKernelClient } from "../../ui-kernel-client/src/index.ts";
import { createRemoteController } from "../src/index.ts";

function createFakeTransport() {
  const sent = [];
  const listeners = new Set();
  return {
    sent,
    transport: {
      async send(command) {
        sent.push(command);
      },
      subscribe(listener) {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      },
    },
  };
}

test("createRemoteController guards non-finite setVolume inputs", async () => {
  const fake = createFakeTransport();
  const client = createKernelClient(fake.transport);
  const controller = createRemoteController(client);

  await controller.setVolume(NaN);
  await controller.setVolume(-Infinity);
  await controller.setVolume(Infinity);

  assert.equal(fake.sent.length, 3);
  for (const cmd of fake.sent) {
    const level = cmd.AudioControl.SetVolume.level_pct;
    assert.equal(Number.isFinite(level), true);
    assert.ok(level >= 0 && level <= 100, `expected ${level} in [0, 100]`);
  }

  assert.deepEqual(fake.sent, [
    { AudioControl: { SetVolume: { level_pct: 0 } } },
    { AudioControl: { SetVolume: { level_pct: 0 } } },
    { AudioControl: { SetVolume: { level_pct: 100 } } },
  ]);

  controller.dispose();
  client.dispose();
});
