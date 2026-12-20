import { afterEach, describe, expect, it } from 'vitest';
import {
  containsSecretPattern,
  type ClientCommand,
  type CoreEvent,
  type CoreTransport,
  type PreviewFrame,
  type TransportConnectionState,
} from '@tvos/protocol';

export interface TransportContractHarness {
  readonly transport: CoreTransport;
  readonly anchorMs: number;
  /** Opens/completes connection if the adapter is async or socket-backed. */
  openConnection(): void;
  /** Triggers a preview frame through the adapter's real binary/event seam. */
  triggerPreview(jpeg: Uint8Array): Promise<void>;
  /** Cleans up listeners and timers. */
  close(): void;
}

/**
 * Shared CoreTransport conformance contract (fast-tests Law 2: Zero Bilateral Blind Mocks).
 * Runs identical assertions against both in-memory fakes (MockCoreEngine) and wire
 * transport adapters (WebSocketTransport over an in-memory loopback WebSocket).
 */
export function RunTransportContract(
  adapterName: string,
  makeHarness: () => TransportContractHarness
): void {
  describe(`CoreTransport contract [${adapterName}]`, () => {
    let active: TransportContractHarness | null = null;

    afterEach(() => {
      if (active) {
        active.close();
        active = null;
      }
    });

    it('transitions connection state cleanly and supports unsubscribe', () => {
      active = makeHarness();
      const { transport } = active;

      expect(transport.getConnectionState()).toBe('disconnected');

      const observed: TransportConnectionState[] = [];
      const unsub = transport.onConnectionState((s) => observed.push(s));

      transport.connect();
      active.openConnection();
      expect(transport.getConnectionState()).toBe('connected');
      expect(observed.at(-1)).toBe('connected');

      unsub();
      transport.disconnect();
      expect(transport.getConnectionState()).toBe('disconnected');
      // Unsubscribed listener must not receive 'disconnected'
      expect(observed.at(-1)).toBe('connected');
    });

    it('emits WELCOME handshake and initial snapshots on connect', () => {
      active = makeHarness();
      const { transport } = active;

      const events: CoreEvent[] = [];
      transport.onEvent((e) => events.push(e));

      transport.connect();
      active.openConnection();

      const welcome = events.find(
        (e): e is Extract<CoreEvent, { type: 'WELCOME' }> => e.type === 'WELCOME'
      );
      expect(welcome).toBeDefined();
      expect(welcome!.protocolVersion).toBe(1);
      expect(welcome!.channels.length).toBeGreaterThan(0);
      expect(welcome!.player.lastAckTxId).toBe(0);

      expect(events.some((e) => e.type === 'SYSTEM_STATE')).toBe(true);
      expect(events.some((e) => e.type === 'CAST_STATE')).toBe(true);
      expect(events.some((e) => e.type === 'QUICK_RESUME_LIST')).toBe(true);
      expect(events.some((e) => e.type === 'EPG_SLICE')).toBe(true);
    });

    it('acknowledges sequential commands with strictly monotonic lastAckTxId', () => {
      active = makeHarness();
      const { transport } = active;

      const playerStates: Array<Extract<CoreEvent, { type: 'PLAYER_STATE' }>['player']> = [];
      transport.onEvent((e) => {
        if (e.type === 'PLAYER_STATE') {
          playerStates.push(e.player);
        }
      });

      transport.connect();
      active.openConnection();

      const cmds: ClientCommand[] = [
        { type: 'SET_PAUSED', txId: 1, paused: true },
        { type: 'SET_VOLUME', txId: 2, volume: 42 },
        { type: 'SET_PAUSED', txId: 3, paused: false },
      ];
      for (const cmd of cmds) {
        transport.sendCommand(cmd);
      }

      expect(playerStates.length).toBeGreaterThanOrEqual(3);
      const lastThree = playerStates.slice(-3);
      expect(lastThree.map((p) => p.lastAckTxId)).toEqual([1, 2, 3]);
      expect(lastThree[0].paused).toBe(true);
      expect(lastThree[1].volume).toBe(42);
      expect(lastThree[2].paused).toBe(false);
    });

    it('emits COMMAND_ERROR preserving txId on out-of-window seek and fault injection with failure atomicity', () => {
      active = makeHarness();
      const { transport, anchorMs } = active;

      const events: CoreEvent[] = [];
      transport.onEvent((e) => events.push(e));

      transport.connect();
      active.openConnection();

      const welcome = events.find(
        (e): e is Extract<CoreEvent, { type: 'WELCOME' }> => e.type === 'WELCOME'
      )!;
      const initialMode = welcome.player.mode;

      // Out-of-window seek (> 200h in the past) must emit COMMAND_ERROR with exact txId
      transport.sendCommand({
        type: 'SEEK_TO',
        txId: 10,
        targetMs: anchorMs - 200 * 3_600_000,
      });

      const outOfWindowErr = events.find(
        (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
          e.type === 'COMMAND_ERROR' && e.txId === 10
      );
      expect(outOfWindowErr).toBeDefined();
      expect(outOfWindowErr!.code).toBe('OUT_OF_WINDOW');

      // Failure atomicity: subsequent fault injection must preserve txId and leave player mode unchanged
      transport.sendCommand({
        type: 'INJECT_MOCK_FAULT',
        fault: 'next_command_error',
        code: 'DRM_FAILED',
      });
      transport.sendCommand({
        type: 'SET_PAUSED',
        txId: 11,
        paused: true,
      });

      const faultErr = events.find(
        (e): e is Extract<CoreEvent, { type: 'COMMAND_ERROR' }> =>
          e.type === 'COMMAND_ERROR' && e.txId === 11
      );
      expect(faultErr).toBeDefined();
      expect(faultErr!.code).toBe('DRM_FAILED');

      // Valid command after error succeeds and confirms mode was not corrupted by failed commands
      transport.sendCommand({ type: 'SET_VOLUME', txId: 12, volume: 70 });
      const afterValid = [...events]
        .reverse()
        .find((e): e is Extract<CoreEvent, { type: 'PLAYER_STATE' }> => e.type === 'PLAYER_STATE');
      expect(afterValid?.player.lastAckTxId).toBe(12);
      expect(afterValid?.player.mode).toBe(initialMode);
      expect(afterValid?.player.paused).toBe(false);
      expect(afterValid?.player.volume).toBe(70);
    });

    it('never leaks raw secret patterns in emitted CoreEvent payloads', () => {
      active = makeHarness();
      const { transport } = active;

      const events: CoreEvent[] = [];
      transport.onEvent((e) => events.push(e));

      transport.connect();
      active.openConnection();

      transport.sendCommand({
        type: 'ONBOARDING_ACTION',
        txId: 20,
        service: 'youtube',
        flow: 'keys',
        action: 'start',
      });

      expect(events.length).toBeGreaterThan(0);
      for (const ev of events) {
        expect(containsSecretPattern(JSON.stringify(ev))).toBe(false);
      }
    });

    it('delivers binary PreviewFrame payloads, supports touch deltas, and honors listener unsubscribe', async () => {
      active = makeHarness();
      const { transport } = active;

      const previewA: PreviewFrame[] = [];
      const previewB: PreviewFrame[] = [];
      const unsubA = transport.onPreviewFrame((f) => previewA.push(f));
      transport.onPreviewFrame((f) => previewB.push(f));

      const eventsA: CoreEvent[] = [];
      const eventsB: CoreEvent[] = [];
      const unsubEvA = transport.onEvent((e) => eventsA.push(e));
      transport.onEvent((e) => eventsB.push(e));

      transport.connect();
      active.openConnection();

      // Binary 0x01 touch delta succeeds cleanly
      expect(() =>
        transport.sendTouchDelta({
          tap: true,
          phaseEnd: true,
          rightClick: false,
          scroll: false,
          dx: 12,
          dy: -8,
        })
      ).not.toThrow();

      const jpeg1 = new Uint8Array([0xff, 0xd8, 0x11, 0x22, 0xff, 0xd9]);
      await active.triggerPreview(jpeg1);
      expect(previewA).toHaveLength(1);
      expect(previewB).toHaveLength(1);
      expect(previewA[0].jpeg).toEqual(jpeg1);
      expect(previewB[0].jpeg).toEqual(jpeg1);

      // Unsubscribe A; only B receives subsequent events and preview frames
      unsubA();
      unsubEvA();
      const eventsACountBefore = eventsA.length;
      const eventsBCountBefore = eventsB.length;

      transport.sendCommand({ type: 'SET_VOLUME', txId: 30, volume: 33 });
      expect(eventsA.length).toBe(eventsACountBefore);
      expect(eventsB.length).toBeGreaterThan(eventsBCountBefore);

      const jpeg2 = new Uint8Array([0xff, 0xd8, 0x33, 0x44, 0xff, 0xd9]);
      await active.triggerPreview(jpeg2);
      expect(previewA).toHaveLength(1);
      expect(previewB).toHaveLength(2);
      expect(previewB[1].jpeg).toEqual(jpeg2);
    });
  });
}
