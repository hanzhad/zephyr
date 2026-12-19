import { describe, expect, it } from 'vitest';
import type { ChannelSummary, EpgProgram } from '@tvos/protocol';
import { createDemoChannels, createDemoEpg, DEFAULT_DEMO_ANCHOR_MS } from '@tvos/mock-core';
import { EpgLocalStore } from '../src/epg-store.js';

describe('EpgLocalStore', () => {
  it('falls back gracefully when indexedDB is absent in Node', async () => {
    const store = new EpgLocalStore();
    expect(store.isIndexedDbAvailable()).toBe(false);

    await expect(store.hydrateFromIndexedDb()).resolves.toBe(false);
    await expect(store.flushToIndexedDb()).resolves.toBeUndefined();

    const ch: ChannelSummary = {
      id: 'ch_test',
      number: 7,
      title: 'Test HD',
      logoUri: 'cache://logo/ch_test',
      archiveHours: 24,
    };
    store.upsertChannels([ch]);
    store.upsertPrograms([
      {
        id: 'p1',
        channelId: 'ch_test',
        title: 'Вечерний выпуск',
        startMs: 1000,
        endMs: 2000,
        canArchive: true,
      },
    ]);

    expect(store.getStats().channelCount).toBe(1);
    expect(store.getStats().programCount).toBe(1);
    expect(store.search('вечерний').programs).toHaveLength(1);

    await expect(store.clear()).resolves.toBeUndefined();
    expect(store.getStats().programCount).toBe(0);
  });

  it('searches 500+ EPG programs synchronously in < 5 ms', () => {
    const store = new EpgLocalStore();
    const channels = createDemoChannels();
    const basePrograms = createDemoEpg(channels, DEFAULT_DEMO_ANCHOR_MS);
    expect(basePrograms.length).toBeGreaterThan(500);

    // Insert programs before channels too, to verify out-of-order re-indexing
    store.upsertPrograms(basePrograms);
    store.upsertChannels(channels);

    const stats = store.getStats();
    expect(stats.channelCount).toBe(channels.length);
    expect(stats.programCount).toBe(basePrograms.length);

    // Deterministic warm-up across representative queries before measuring steady-state search
    const queries = ['МастерШеф', 'ТСН', 'Discovery', 'Бокс', 'Космос'];
    for (const q of queries) {
      store.search(q, 30);
    }

    for (const q of queries) {
      const t0 = performance.now();
      const res = store.search(q, 30);
      const elapsed = performance.now() - t0;

      expect(res.totalCount).toBeGreaterThan(0);
      expect(res.durationMs).toBeLessThan(5);
      expect(elapsed).toBeLessThan(5);
    }
  });

  it('matches channels by number, exact/partial title, and Cyrillic ё normalization', () => {
    const store = new EpgLocalStore();
    const channels: ChannelSummary[] = [
      {
        id: 'ch_stb',
        number: 1,
        title: 'СТБ HD',
        logoUri: 'cache://logo/ch_stb',
        archiveHours: 168,
      },
      {
        id: 'ch_novyi',
        number: 4,
        title: 'Новий канал',
        logoUri: 'cache://logo/ch_novyi',
        archiveHours: 168,
      },
    ];
    const programs: EpgProgram[] = [
      {
        id: 'ep1',
        channelId: 'ch_stb',
        title: 'Звёздный путь',
        subtitle: 'Спецвыпуск',
        startMs: 100_000,
        endMs: 200_000,
        canArchive: true,
      },
      {
        id: 'ep2',
        channelId: 'ch_novyi',
        title: 'Le Маршрутка',
        subtitle: 'Тревел-шоу',
        startMs: 200_000,
        endMs: 300_000,
        canArchive: false,
      },
    ];

    store.upsertChannels(channels);
    store.upsertPrograms(programs);

    const byNum = store.search('1');
    expect(byNum.channels[0]?.id).toBe('ch_stb');

    const byYo = store.search('звездный');
    expect(byYo.programs.map((p) => p.program.id)).toContain('ep1');

    const bySub = store.search('тревел');
    expect(bySub.programs.map((p) => p.program.id)).toContain('ep2');
    expect(bySub.programs[0]?.channel?.id).toBe('ch_novyi');
  });

  it('searches 1,000+ EPG programs synchronously in < 5 ms', () => {
    const store = new EpgLocalStore();
    const channels = createDemoChannels();
    const basePrograms = createDemoEpg(channels, DEFAULT_DEMO_ANCHOR_MS);
    const expanded: EpgProgram[] = [...basePrograms];
    for (let i = 0; expanded.length < 1500; i += 1) {
      const src = basePrograms[i % basePrograms.length];
      expanded.push({
        ...src,
        id: `${src.id}_dup_${i}`,
        startMs: src.startMs + (i + 1) * 86_400_000,
        endMs: src.endMs + (i + 1) * 86_400_000,
      });
    }
    expect(expanded.length).toBeGreaterThanOrEqual(1500);

    store.upsertChannels(channels);
    store.upsertPrograms(expanded);

    // Deterministic warm-up across representative queries before measuring steady-state search
    const queries = ['МастерШеф', 'Discovery', 'Холостяк', 'Факти', 'Космос'];
    for (const q of queries) {
      store.search(q, 30);
    }

    for (const q of queries) {
      const t0 = performance.now();
      const res = store.search(q, 30);
      const elapsed = performance.now() - t0;
      expect(res.totalCount).toBeGreaterThan(0);
      expect(res.durationMs).toBeLessThan(5);
      expect(elapsed).toBeLessThan(5);
    }
  });

  it('TC-15: prunes EPG programs older than 7 days from memory and search index', () => {
    const store = new EpgLocalStore();
    const now = DEFAULT_DEMO_ANCHOR_MS;
    const day = 86_400_000;

    store.upsertChannels([
      {
        id: 'ch_1',
        number: 1,
        title: 'Перший HD',
        logoUri: 'cache://logo/1',
        archiveHours: 168,
      },
    ]);
    store.upsertPrograms([
      {
        id: 'old_prog',
        channelId: 'ch_1',
        title: 'Старовинне шоу',
        startMs: now - 9 * day,
        endMs: now - 8 * day,
      },
      {
        id: 'fresh_prog',
        channelId: 'ch_1',
        title: 'Свіже шоу',
        startMs: now - 2 * day,
        endMs: now - 2 * day + 3_600_000,
      },
    ]);

    expect(store.getProgramsForChannel('ch_1')).toHaveLength(2);
    const pruned = store.pruneExpired(now);
    expect(pruned).toBe(1);
    expect(store.getProgramsForChannel('ch_1').map((p) => p.id)).toEqual(['fresh_prog']);
    expect(store.search('Старовинне').programs).toHaveLength(0);
    expect(store.search('Свіже').programs).toHaveLength(1);
  });
});
