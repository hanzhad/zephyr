import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import esbuild from 'esbuild';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import type { ClientCommand, SceneOp, TvOsHostEvent } from '@tvos/protocol';

const FIXED_NOW_MS = new Date(2026, 11, 18, 20, 0, 0, 0).getTime();

let inMemoryBundleCode = '';

async function flushMicrotasks(ticks = 6): Promise<void> {
  for (let i = 0; i < ticks; i += 1) {
    await Promise.resolve();
  }
}

describe('QuickJS tv-shell.js DOM-less bundle', () => {
  beforeAll(async () => {
    const here = path.dirname(fileURLToPath(import.meta.url));
    const entryPoint = path.resolve(here, '../src/quickjs-entry.tsx');
    const built = await esbuild.build({
      entryPoints: [entryPoint],
      bundle: true,
      format: 'iife',
      platform: 'neutral',
      mainFields: ['module', 'main'],
      target: 'es2020',
      define: { 'process.env.NODE_ENV': '"production"' },
      banner: {
        js: 'globalThis.process = globalThis.process || { env: { NODE_ENV: "production" } };',
      },
      write: false,
    });
    inMemoryBundleCode = built.outputFiles[0]?.text ?? '';
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('bundles in-memory and processes KEY_INPUT inside vm.runInNewContext without window or document (0 sleeps)', async () => {
    expect(inMemoryBundleCode.length).toBeGreaterThan(10_000);

    vi.useFakeTimers();
    vi.setSystemTime(FIXED_NOW_MS);

    const flushedBatches: SceneOp[][] = [];
    const sentCommands: ClientCommand[] = [];
    let hostListener: ((event: TvOsHostEvent) => void) | null = null;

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
      setTimeout: globalThis.setTimeout,
      clearTimeout: globalThis.clearTimeout,
      setInterval: globalThis.setInterval,
      clearInterval: globalThis.clearInterval,
      queueMicrotask: globalThis.queueMicrotask,
      Date: globalThis.Date,
      console,
    };
    sandbox.globalThis = sandbox;

    vm.runInNewContext(inMemoryBundleCode, sandbox, { filename: 'tv-shell.js' });

    expect(sandbox.window).toBeUndefined();
    expect(sandbox.document).toBeUndefined();
    expect(sandbox.navigator).toBeUndefined();
    expect(sandbox.HTMLElement).toBeUndefined();
    expect(sandbox.localStorage).toBeUndefined();
    expect(flushedBatches.length).toBeGreaterThan(0);
    expect(flushedBatches[0]?.some((op) => op[0] === 1 || op[0] === 2)).toBe(true);

    // Flush passive effects (React 18 schedules passive effects via MessageChannel/setTimeout)
    vi.advanceTimersByTime(0);
    await flushMicrotasks();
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
    const commit = async () => {
      vi.advanceTimersByTime(0);
      await flushMicrotasks();
    };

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
        serverTimeMs: FIXED_NOW_MS,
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
          startMs: FIXED_NOW_MS - 1_800_000,
          endMs: FIXED_NOW_MS + 1_800_000,
          canArchive: true,
        },
      ],
    });
    await commit();
    expect(drainVisibleTexts().some((s) => s.includes('SWEET.TV'))).toBe(true);

    // Home -> SWEET.TV Live
    hostListener!({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await commit();
    expect(drainVisibleTexts().some((s) => s.includes('СТБ HD'))).toBe(true);

    // SWEET.TV -> Channel Guide
    hostListener!({ type: 'KEY_INPUT', key: 'INFO', repeat: false });
    await commit();
    expect(drainVisibleTexts().some((s) => s.includes('Programme guide'))).toBe(true);

    // Channel Guide -> Fullscreen OSD
    hostListener!({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await commit();
    expect(sentCommands.some((c) => c.type === 'PLAY_CHANNEL')).toBe(true);
    expect(drainVisibleTexts().some((s) => s.includes('From start'))).toBe(true);

    // Fullscreen OSD -> Mini-Player
    hostListener!({ type: 'KEY_INPUT', key: 'BACK', repeat: false });
    await commit();
    expect(drainVisibleTexts().some((s) => s.includes('OK to expand'))).toBe(true);

    // Mini-Player -> Home -> YouTube
    hostListener!({ type: 'KEY_INPUT', key: 'HOME', repeat: false });
    hostListener!({ type: 'KEY_INPUT', key: 'RIGHT', repeat: false });
    hostListener!({ type: 'KEY_INPUT', key: 'OK', repeat: false });
    await commit();
    expect(
      sentCommands.some((c) => c.type === 'LOAD_CATALOG' && c.source === 'youtube')
    ).toBe(true);
    expect(drainVisibleTexts().some((s) => s.includes('YouTube'))).toBe(true);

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
          expiresMs: FIXED_NOW_MS + 60_000,
        },
      ],
    });
    await commit();
    expect(drainVisibleTexts().some((s) => s.includes('Key Setup'))).toBe(true);

    // Onboarding -> Cast
    hostListener!({
      type: 'CAST_STATE',
      cast: {
        owner: 'airplay',
        deviceName: 'iPhone 15',
        pinCode: '9182',
        sinceMs: FIXED_NOW_MS,
      },
    });
    await commit();
    expect(drainVisibleTexts().some((s) => s.includes('PIN: 9182'))).toBe(true);
  });
});
