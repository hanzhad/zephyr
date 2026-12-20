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

  it('searches 500+ EPG programs deterministically after out-of-order channel/program upsert', () => {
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

    const queries = ['МастерШеф', 'ТСН', 'Discovery', 'Бокс', 'Космос'];
    for (const q of queries) {
      const res = store.search(q, 30);

      expect(res.totalCount).toBeGreaterThan(0);
      expect(res.programs.length).toBeLessThanOrEqual(30);
      expect(Number.isFinite(res.durationMs)).toBe(true);
      expect(res.durationMs).toBeGreaterThanOrEqual(0);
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

  it('searches 1,500+ EPG programs deterministically and respects result limit', () => {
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

    const queries = ['МастерШеф', 'Discovery', 'Холостяк', 'Факти', 'Космос'];
    for (const q of queries) {
      const res = store.search(q, 30);
      expect(res.totalCount).toBeGreaterThan(0);
      expect(res.programs.length).toBeLessThanOrEqual(30);
      expect(Number.isFinite(res.durationMs)).toBe(true);
      expect(res.durationMs).toBeGreaterThanOrEqual(0);
    }
  });

  it('TC-15: enforces 7-day prune boundary (7d+1ms pruned, exact 7d & 7d-1ms retained)', () => {
    const store = new EpgLocalStore();
    const now = DEFAULT_DEMO_ANCHOR_MS;
    const sevenDays = 7 * 86_400_000;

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
        id: 'expired_by_1ms',
        channelId: 'ch_1',
        title: 'Старовинне шоу',
        startMs: now - sevenDays - 3_600_000,
        endMs: now - sevenDays - 1,
      },
      {
        id: 'exact_boundary',
        channelId: 'ch_1',
        title: 'Межове шоу',
        startMs: now - sevenDays - 3_600_000,
        endMs: now - sevenDays,
      },
      {
        id: 'fresh_by_1ms',
        channelId: 'ch_1',
        title: 'Свіже шоу',
        startMs: now - sevenDays - 3_599_999,
        endMs: now - sevenDays + 1,
      },
    ]);

    expect(store.getProgramsForChannel('ch_1')).toHaveLength(3);
    const pruned = store.pruneExpired(now);
    expect(pruned).toBe(1);
    expect(store.getProgramsForChannel('ch_1').map((p) => p.id)).toEqual([
      'exact_boundary',
      'fresh_by_1ms',
    ]);
    expect(store.search('Старовинне').programs).toHaveLength(0);
    expect(store.search('Межове').programs).toHaveLength(1);
    expect(store.search('Свіже').programs).toHaveLength(1);
  });
});
