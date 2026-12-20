import { describe, expect, it } from 'vitest';
import type { ChannelSummary, EpgProgram } from '@tvos/protocol';
import {
  PhoneImageCache,
  isProgramArchiveExpired,
  resolvePhoneImageUrl,
} from '../src/utils.js';

describe('phone-remote pure utilities (node env)', () => {
  describe('isProgramArchiveExpired boundary matrix', () => {
    const now = Date.UTC(2026, 2, 15, 18, 0, 0);
    const hour = 3_600_000;
    const baseChannel: ChannelSummary = {
      id: 'ch_test',
      number: 1,
      title: 'Test HD',
      logoUri: 'cache://logo/ch_test',
      archiveHours: 24,
    };

    const cases: ReadonlyArray<{
      id: string;
      program: EpgProgram;
      channel: ChannelSummary;
      expected: boolean;
    }> = [
      {
        id: 'expired by 1ms beyond 24h archive window (L+1)',
        program: {
          id: 'p_expired_1ms',
          channelId: 'ch_test',
          title: 'Old Show',
          startMs: now - 25 * hour,
          endMs: now - 24 * hour - 1,
        },
        channel: baseChannel,
        expected: true,
      },
      {
        id: 'exact 24h archive boundary (endMs === cutoff, expired)',
        program: {
          id: 'p_exact',
          channelId: 'ch_test',
          title: 'Boundary Show',
          startMs: now - 25 * hour,
          endMs: now - 24 * hour,
        },
        channel: baseChannel,
        expected: true,
      },
      {
        id: 'within 24h archive window by 1ms (L-1)',
        program: {
          id: 'p_fresh_1ms',
          channelId: 'ch_test',
          title: 'Recent Show',
          startMs: now - 25 * hour,
          endMs: now - 24 * hour + 1,
        },
        channel: baseChannel,
        expected: false,
      },
      {
        id: 'non-seekable channel (archiveHours = 0) marks recent program expired',
        program: {
          id: 'p_recent',
          channelId: 'ch_test',
          title: 'Recent Show',
          startMs: now - 5 * hour,
          endMs: now - 4 * hour,
        },
        channel: { ...baseChannel, archiveHours: 0 },
        expected: true,
      },
      {
        id: 'explicit canArchive: false marks program expired even within window',
        program: {
          id: 'p_blocked',
          channelId: 'ch_test',
          title: 'No Archive',
          startMs: now - 2 * hour,
          endMs: now - hour,
          canArchive: false,
        },
        channel: baseChannel,
        expected: true,
      },
    ];

    it.each(cases)('$id', ({ program, channel, expected }) => {
      expect(isProgramArchiveExpired(program, channel, now)).toBe(expected);
    });
  });

  it('resolves /cache/img proxy URLs, direct HTTPS URLs, and cache:// SVG fallbacks', () => {
    expect(
      resolvePhoneImageUrl(
        'https://cdn.sweet.tv/posters/dune.jpg',
        'http://192.168.2.2:8080/'
      )
    ).toBe(
      'http://192.168.2.2:8080/cache/img?url=https%3A%2F%2Fcdn.sweet.tv%2Fposters%2Fdune.jpg'
    );
    expect(resolvePhoneImageUrl('https://cdn.sweet.tv/posters/dune.jpg')).toBe(
      'https://cdn.sweet.tv/posters/dune.jpg'
    );
    expect(resolvePhoneImageUrl('cache://poster/vod_dune2')).toContain(
      'data:image/svg+xml'
    );
  });

  it('deduplicates prefetches, evicts LRU beyond maxEntries, and enforces 15s error cooldown with deterministic clock', () => {
    const fetchedUrls: string[] = [];
    const cache = new PhoneImageCache({
      maxEntries: 2,
      loader: (url, onDone) => {
        fetchedUrls.push(url);
        onDone(true);
      },
    });

    const u1 = cache.prefetch('https://cdn.sweet.tv/a.jpg', 'http://192.168.2.2:8080');
    const u1Again = cache.prefetch('https://cdn.sweet.tv/a.jpg', 'http://192.168.2.2:8080');
    expect(u1).toBe(u1Again);
    expect(fetchedUrls).toHaveLength(1);

    cache.prefetch('https://cdn.sweet.tv/b.jpg', 'http://192.168.2.2:8080');
    cache.prefetch('https://cdn.sweet.tv/c.jpg', 'http://192.168.2.2:8080');
    expect(cache.getStats().size).toBe(2);
    expect(cache.has(u1)).toBe(false);

    // TC-14: 15s error cooldown prevents render-time infinite retry loops
    let clockMs = 1_000;
    let failedFetches = 0;
    const cooldownCache = new PhoneImageCache({
      now: () => clockMs,
      errorCooldownMs: 15_000,
      loader: (_url, onDone) => {
        failedFetches += 1;
        onDone(false);
      },
    });

    cooldownCache.prefetch('https://cdn.example.com/broken.jpg');
    expect(failedFetches).toBe(1);

    clockMs += 14_999; // L-1: still in cooldown
    cooldownCache.prefetch('https://cdn.example.com/broken.jpg');
    expect(failedFetches).toBe(1);

    clockMs += 1; // L: 15_000ms elapsed -> retry permitted
    cooldownCache.prefetch('https://cdn.example.com/broken.jpg');
    expect(failedFetches).toBe(2);
  });
});
