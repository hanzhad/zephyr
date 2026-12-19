import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import type { ClientCommand, SceneOp, TvOsHostEvent } from '@tvos/protocol';

describe('QuickJS tv-shell.js DOM-less bundle', () => {
  it('mounts and processes KEY_INPUT inside vm.runInNewContext without window or document', async () => {
    const here = path.dirname(fileURLToPath(import.meta.url));
    const bundlePath = path.resolve(here, '../dist/tv-shell.js');
    expect(
      fs.existsSync(bundlePath),
      `Expected built bundle at ${bundlePath}. Run npm run build -w @tvos/tv-shell first.`
    ).toBe(true);

    const bundleCode = fs.readFileSync(bundlePath, 'utf8');
    const flushedBatches: SceneOp[][] = [];
    const sentCommands: ClientCommand[] = [];
    let hostListener: ((event: TvOsHostEvent) => void) | null = null;

    const activeTimers = new Set<ReturnType<typeof setTimeout>>();
    const activeIntervals = new Set<ReturnType<typeof setInterval>>();

    const sandbox: Record<string, unknown> = {
      __TVOS_HOST__: {
        flushOps(ops: SceneOp[]) {
          flushedBatches.push(ops);
        },
        sendCommand(cmd: ClientCommand) {
          sentCommands.push(cmd);
        },
        onEvent(cb: (event: TvOsHostEvent) => void) {
          hostListener = cb;
          return () => {
            hostListener = null;
          };
        },
      },
      setTimeout(fn: (...args: unknown[]) => void, delay?: number, ...args: unknown[]) {
        const handle = setTimeout(fn, delay, ...args);
        activeTimers.add(handle);
        return handle;
      },
      clearTimeout(handle: ReturnType<typeof setTimeout>) {
        activeTimers.delete(handle);
        clearTimeout(handle);
      },
      setInterval(fn: (...args: unknown[]) => void, delay?: number, ...args: unknown[]) {
        const handle = setInterval(fn, delay, ...args);
        activeIntervals.add(handle);
        return handle;
      },
      clearInterval(handle: ReturnType<typeof setInterval>) {
        activeIntervals.delete(handle);
        clearInterval(handle);
      },
      queueMicrotask(fn: () => void) {
        queueMicrotask(fn);
      },
      console,
    };
    sandbox.globalThis = sandbox;

    try {
      vm.runInNewContext(bundleCode, sandbox, { filename: 'tv-shell.js' });

      expect(sandbox.window).toBeUndefined();
      expect(sandbox.document).toBeUndefined();
      expect(sandbox.navigator).toBeUndefined();
      expect(sandbox.HTMLElement).toBeUndefined();
      expect(sandbox.localStorage).toBeUndefined();
      expect(flushedBatches.length).toBeGreaterThan(0);
      expect(flushedBatches[0].some((op) => op[0] === 1 || op[0] === 2)).toBe(true);
      expect(hostListener).not.toBeNull();

      const texts = new Map<number, string>();
      const drainVisibleTexts = () => {
        for (const batch of flushedBatches.splice(0)) {
          for (const op of batch) {
            if (op[0] === 2 || op[0] === 5) texts.set(op[1], op[2]);
            else if (op[0] === 10) texts.delete(op[1]);
          }
        }
        return Array.from(texts.values());
      };
      const waitCommit = () => new Promise((resolve) => setTimeout(resolve, 25));

      const now = Date.now();
      hostListener!({
        type: 'SYSTEM_STATE',
        system: {
          lang: 'en',
          audioOut: 'hdmi',
          cecState: 'on',
          qualityCap: '1080p',
          favourites: [],
          resumePositions: {},
          ytKeysConfigured: true,
          ytSignedIn: true,
          sweettvSignedIn: true,
          deviceIp: '192.168.2.2',
          networkKind: 'wifi',
        },
      });
      hostListener!({
        type: 'WELCOME',
        protocolVersion: 1,
        channels: [
          {
            id: 'ch_stb',
            number: 1,
            title: 'СТБ HD',
            logoUri: 'cache://logo/ch_stb',
            archiveHours: 168,
            categories: ['main'],
          },
        ],
        player: {
          serverTimeMs: now,
          lastAckTxId: 0,
          mode: 'idle',
          channelId: null,
          contentId: null,
          paused: false,
          speed: 1,
          positionMs: 0,
          bufferedAheadMs: 0,
          window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
        },
      });
      hostListener!({
        type: 'EPG_SLICE',
        channelId: 'ch_stb',
        programs: [
          {
            id: 'p_live',
            channelId: 'ch_stb',
            title: 'Evening News',
            startMs: now - 1_800_000,
            endMs: now + 1_800_000,
            canArchive: true,
          },
        ],
      });
      await waitCommit();
      expect(drainVisibleTexts().some((s) => s.includes('SWEET.TV'))).toBe(true);

      // Home -> SWEET.TV (collapsed 80px rail shows icons; split EPG channel list renders 'СТБ HD')
      hostListener!({ type: 'KEY_INPUT', key: 'OK', repeat: false });
      await waitCommit();
      expect(drainVisibleTexts().some((s) => s.includes('СТБ HD'))).toBe(true);

      // SWEET.TV -> Channel Guide
      hostListener!({ type: 'KEY_INPUT', key: 'INFO', repeat: false });
      await waitCommit();
      expect(drainVisibleTexts().some((s) => s.includes('Programme guide'))).toBe(true);

      // Channel Guide -> Fullscreen OSD
      hostListener!({ type: 'KEY_INPUT', key: 'OK', repeat: false });
      await waitCommit();
      expect(sentCommands.some((c) => c.type === 'PLAY_CHANNEL')).toBe(true);
      expect(drainVisibleTexts().some((s) => s.includes('From start'))).toBe(true);

      // Fullscreen OSD -> Mini-Player
      hostListener!({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
      await waitCommit();
      expect(drainVisibleTexts().some((s) => s.includes('OK to expand'))).toBe(true);

      // Mini-Player -> Home -> YouTube (collapsed 80px rail shows icons; header shows Search)
      hostListener!({ type: 'KEY_INPUT', key: 'HOME', repeat: false });
      hostListener!({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
      hostListener!({ type: 'KEY_INPUT', key: 'OK', repeat: false });
      await waitCommit();
      expect(sentCommands.some((c) => c.type === 'LOAD_CATALOG' && c.source === 'youtube')).toBe(
        true
      );
      expect(drainVisibleTexts().some((s) => s.includes('Search'))).toBe(true);

      // YouTube -> Onboarding
      hostListener!({
        type: 'ONBOARDING_STATE',
        docs: [
          {
            v: 1,
            service: 'youtube',
            flow: 'keys',
            state: 'active',
            title: { tv: 'Key Setup', phone: 'Key Setup' },
            step: 0,
            steps: [{ id: 's1', tv: 'Create project', phone: 'Create project' }],
            expiresMs: now + 60_000,
          },
        ],
      });
      await waitCommit();
      expect(drainVisibleTexts().some((s) => s.includes('Key Setup'))).toBe(true);

      // Onboarding -> Cast
      hostListener!({
        type: 'CAST_STATE',
        cast: {
          owner: 'airplay',
          deviceName: 'iPhone 15',
          pinCode: '9182',
          sinceMs: now,
        },
      });
      await waitCommit();
      expect(drainVisibleTexts().some((s) => s.includes('PIN: 9182'))).toBe(true);
    } finally {
      for (const t of activeTimers) clearTimeout(t);
      for (const i of activeIntervals) clearInterval(i);
    }
  });
});
