import test from "node:test";
import assert from "node:assert/strict";

const ENTRY_URL = new URL("../src/index.ts", import.meta.url);

function createFakeSocket({ sendImpl } = {}) {
  const sock = {
    readyState: 0,
    onopen: null,
    onclose: null,
    onmessage: null,
    onerror: null,
    send(data) {
      if (sendImpl) {
        sendImpl(data);
      }
    },
    close() {
      this.readyState = 3;
      if (this.onclose) this.onclose();
    },
    open() {
      this.readyState = 1;
      if (this.onopen) this.onopen();
    },
  };
  return sock;
}

test("send rejects instead of throwing synchronously for oversized Play command", async () => {
  const mod = await import(ENTRY_URL.href);
  const sock = createFakeSocket();
  const transport = mod.createWsKernelTransport({
    url: "ws://localhost:0/ws",
    createSocket: () => sock,
  });
  sock.open();

  try {
    let promise;
    assert.doesNotThrow(() => {
      promise = transport.send({ Play: { media_id: "a".repeat(65536), gen: 1 } });
    });
    assert.equal(typeof promise?.then, "function");
    await assert.rejects(promise, /MAX_FRAME_BYTES/);
  } finally {
    transport.dispose();
  }
});

test("send rejects instead of throwing synchronously when socket.send throws", async () => {
  const mod = await import(ENTRY_URL.href);
  const sendError = new Error("socket send boom");
  const sock = createFakeSocket({
    sendImpl() {
      throw sendError;
    },
  });
  const transport = mod.createWsKernelTransport({
    url: "ws://localhost:0/ws",
    createSocket: () => sock,
  });
  sock.open();

  try {
    let promise;
    assert.doesNotThrow(() => {
      promise = transport.send({ HardwareKey: "Select" });
    });
    assert.equal(typeof promise?.then, "function");
    await assert.rejects(promise, (err) => err === sendError);
  } finally {
    transport.dispose();
  }
});
