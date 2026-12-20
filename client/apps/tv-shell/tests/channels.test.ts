import { describe, expect, it } from 'vitest';
import type {
  AbrCap,
  ChannelSummary,
  EpgProgram,
  SystemStateSnapshot,
  VodCatalogItem,
} from '@tvos/protocol';
import {
  buildGuideDayTabs,
  buildSplitEpgProgramRows,
  classifyGuideProgram,
  collapseComingSoonEpisodes,
  computeDayOffset,
  computeTabWindow,
  filterAndDeduplicateChannels,
  filterProgramsByDay,
  findDefaultGuideCursor,
  getDayBoundsMs,
  getLocalizedSectionLabel,
  isMovieComingSoon,
  isUhdChannelTitle,
  mergeEpgPrograms,
  normalizeSweetTvChips,
  resolveHeroArtwork,
  resolveNextUpForShell,
  SWEETTV_CHANNEL_TABS,
} from '../src/utils/channels.js';

const BASE_NOW_MS = new Date(2026, 11, 18, 15, 30, 0, 0).getTime();
const HOUR_MS = 3_600_000;

function makeChannel(overrides: Partial<ChannelSummary> = {}): ChannelSummary {
  return {
    id: 'ch_1',
    number: 1,
    title: '1+1 HD',
    logoUri: 'cache://logo/ch_1',
    archiveHours: 168,
    categories: ['main'],
    ...overrides,
  };
}

describe('channels.ts pure T0 BVA suite', () => {
  describe('isUhdChannelTitle & filterAndDeduplicateChannels', () => {
    const sampleChannels: ChannelSummary[] = [
      makeChannel({ id: 'sd_1', number: 1, title: 'СТБ', categories: ['main'] }),
      makeChannel({ id: 'hd_1', number: 2, title: 'СТБ HD', categories: ['main'] }),
      makeChannel({ id: 'sd_only', number: 3, title: 'ICTV', categories: ['main', 'g:news'] }),
      makeChannel({ id: 'uhd_4k', number: 4, title: 'EuroSport 4K', categories: ['g:sport'] }),
      makeChannel({ id: 'uhd_tag', number: 5, title: 'Love Nature UHD', categories: ['g:knowledge'] }),
      makeChannel({ id: 'hd_sport', number: 6, title: 'Setanta Sports HD', categories: ['g:sport'] }),
    ];

    it.each([
      { title: 'EuroSport 4K', expected: true },
      { title: 'Love Nature UHD', expected: true },
      { title: '4k Cinema', expected: true },
      { title: 'СТБ HD', expected: false },
      { title: 'Channel 4K00', expected: false },
      { title: '', expected: false },
    ])('isUhdChannelTitle("$title") -> $expected', ({ title, expected }) => {
      expect(isUhdChannelTitle(title)).toBe(expected);
    });

    it.each<{
      id: string;
      cap: AbrCap;
      category: string;
      query: string;
      expectedIds: string[];
    }>([
      {
        id: '1080p cap strips 4K/UHD and SD twin when HD exists',
        cap: '1080p',
        category: 'all',
        query: '',
        expectedIds: ['hd_1', 'sd_only', 'hd_sport'],
      },
      {
        id: '720p cap strips 4K/UHD and SD twin',
        cap: '720p',
        category: 'all',
        query: '',
        expectedIds: ['hd_1', 'sd_only', 'hd_sport'],
      },
      {
        id: 'unlimited cap preserves 4K/UHD while still deduping SD twin',
        cap: 'unlimited',
        category: 'all',
        query: '',
        expectedIds: ['hd_1', 'sd_only', 'uhd_4k', 'uhd_tag', 'hd_sport'],
      },
      {
        id: 'category filter isolates sport channels',
        cap: 'unlimited',
        category: 'g:sport',
        query: '',
        expectedIds: ['uhd_4k', 'hd_sport'],
      },
      {
        id: 'query matches case-insensitive title substring',
        cap: '1080p',
        category: 'all',
        query: 'setanta',
        expectedIds: ['hd_sport'],
      },
      {
        id: 'query matches channel number',
        cap: '1080p',
        category: 'all',
        query: '3',
        expectedIds: ['sd_only'],
      },
      {
        id: 'empty result on unmatched query',
        cap: '1080p',
        category: 'all',
        query: 'nonexistent',
        expectedIds: [],
      },
    ])('$id', ({ cap, category, query, expectedIds }) => {
      const result = filterAndDeduplicateChannels(sampleChannels, cap, category, query);
      expect(result.map((c) => c.id)).toEqual(expectedIds);
    });
  });

  describe('classifyGuideProgram BVA (L-1 / L / L+1 boundaries)', () => {
    const ch72h = makeChannel({ archiveHours: 72 });
    const chNoArch = makeChannel({ archiveHours: 0 });
    const cutoff72h = BASE_NOW_MS - 72 * HOUR_MS;

    const makeProg = (
      id: string,
      startMs: number,
      endMs: number,
      canArchive = true
    ): EpgProgram => ({
      id,
      channelId: ch72h.id,
      title: id,
      startMs,
      endMs,
      canArchive,
    });

    it.each([
      {
        id: 'live at exact startMs == nowMs',
        prog: makeProg('p_start', BASE_NOW_MS, BASE_NOW_MS + HOUR_MS),
        ch: ch72h,
        status: 'live',
        playable: true,
      },
      {
        id: 'live at endMs == nowMs + 1ms (L-1 before end)',
        prog: makeProg('p_almost_end', BASE_NOW_MS - HOUR_MS, BASE_NOW_MS + 1),
        ch: ch72h,
        status: 'live',
        playable: true,
      },
      {
        id: 'past program at exact endMs == nowMs transitions to archive',
        prog: makeProg('p_just_ended', BASE_NOW_MS - HOUR_MS, BASE_NOW_MS),
        ch: ch72h,
        status: 'archive',
        playable: true,
      },
      {
        id: 'future at startMs == nowMs + 1ms',
        prog: makeProg('p_future', BASE_NOW_MS + 1, BASE_NOW_MS + HOUR_MS),
        ch: ch72h,
        status: 'future',
        playable: false,
      },
      {
        id: 'archive eligible at cutoff + 1ms (L+1)',
        prog: makeProg('p_arch_ok', cutoff72h - HOUR_MS, cutoff72h + 1),
        ch: ch72h,
        status: 'archive',
        playable: true,
      },
      {
        id: 'expired at exact cutoff (L)',
        prog: makeProg('p_arch_exact', cutoff72h - HOUR_MS, cutoff72h),
        ch: ch72h,
        status: 'expired',
        playable: false,
      },
      {
        id: 'expired at cutoff - 1ms (L-1)',
        prog: makeProg('p_arch_old', cutoff72h - 2 * HOUR_MS, cutoff72h - 1),
        ch: ch72h,
        status: 'expired',
        playable: false,
      },
      {
        id: 'expired when canArchive === false',
        prog: makeProg('p_no_flag', BASE_NOW_MS - 2 * HOUR_MS, BASE_NOW_MS - HOUR_MS, false),
        ch: ch72h,
        status: 'expired',
        playable: false,
      },
      {
        id: 'expired when channel archiveHours === 0',
        prog: makeProg('p_no_ch_arch', BASE_NOW_MS - 2 * HOUR_MS, BASE_NOW_MS - HOUR_MS),
        ch: chNoArch,
        status: 'expired',
        playable: false,
      },
    ])('$id', ({ prog, ch, status, playable }) => {
      const row = classifyGuideProgram(prog, ch, BASE_NOW_MS);
      expect(row.status).toBe(status);
      expect(row.playable).toBe(playable);
    });
  });

  describe('buildGuideDayTabs & computeTabWindow BVA', () => {
    it.each([
      { archiveHours: 0, expectedCount: 4, firstOffset: 0, lastOffset: 3 },
      { archiveHours: 24, expectedCount: 5, firstOffset: -1, lastOffset: 3 },
      { archiveHours: 168, expectedCount: 11, firstOffset: -7, lastOffset: 3 },
      { archiveHours: 500, expectedCount: 11, firstOffset: -7, lastOffset: 3 },
    ])(
      'archiveHours=$archiveHours builds $expectedCount day tabs ($firstOffset..$lastOffset)',
      ({ archiveHours, expectedCount, firstOffset, lastOffset }) => {
        const tabs = buildGuideDayTabs(makeChannel({ archiveHours }), 'en', BASE_NOW_MS);
        expect(tabs).toHaveLength(expectedCount);
        expect(tabs[0]?.offset === firstOffset).toBe(true);
        expect(tabs[tabs.length - 1]?.offset).toBe(lastOffset);
        const today = tabs.find((tab) => tab.offset === 0);
        expect(today?.id).toBe('today');
        expect(today?.label).toBe('Today');
      }
    );

    it.each([
      { total: 0, anchor: 0, max: 7, want: { start: 0, end: 0, hasLeft: false, hasRight: false } },
      { total: 5, anchor: 2, max: 7, want: { start: 0, end: 5, hasLeft: false, hasRight: false } },
      { total: 7, anchor: 3, max: 7, want: { start: 0, end: 7, hasLeft: false, hasRight: false } },
      { total: 11, anchor: 0, max: 7, want: { start: 0, end: 7, hasLeft: false, hasRight: true } },
      { total: 11, anchor: 5, max: 7, want: { start: 2, end: 9, hasLeft: true, hasRight: true } },
      { total: 11, anchor: 10, max: 7, want: { start: 4, end: 11, hasLeft: true, hasRight: false } },
      { total: 11, anchor: 99, max: 7, want: { start: 4, end: 11, hasLeft: true, hasRight: false } },
    ])('computeTabWindow($total, $anchor, $max)', ({ total, anchor, max, want }) => {
      expect(computeTabWindow(total, anchor, max)).toEqual(want);
    });
  });

  describe('collapseComingSoonEpisodes, isMovieComingSoon & resolveNextUpForShell', () => {
    it('collapses consecutive comingSoon episodes while keeping non-trailing playable rows aligned', () => {
      const rows = collapseComingSoonEpisodes(
        [
          { id: 'e1', number: 1, title: 'Pilot', durationMs: 2_700_000 },
          { id: 'e2', number: 2, title: 'Unreleased A', durationMs: 0, comingSoon: true },
          { id: 'e3', number: 3, title: 'Unreleased B', durationMs: 0, comingSoon: true },
          { id: 'e4', number: 4, title: 'Finale', durationMs: 3_000_000 },
          { id: 'e5', number: 5, title: 'Special', durationMs: 0, comingSoon: true },
        ],
        'Soon'
      );

      expect(rows.map((r) => ({ type: r.type, id: r.id, title: r.title, count: r.count }))).toEqual([
        { type: 'episode', id: 'e1', title: '1. Pilot', count: undefined },
        { type: 'coming_soon_group', id: 'soon_e2', title: 'Soon (+2)', count: 2 },
        { type: 'episode', id: 'e4', title: '4. Finale', count: undefined },
        { type: 'coming_soon_group', id: 'soon_e5', title: 'Special · Soon', count: 1 },
      ]);
    });

    it('detects unreleased movies and all-comingSoon series', () => {
      expect(isMovieComingSoon({ id: 'm1', kind: 'movie', title: 'Dune', posterUri: '', released: false })).toBe(true);
      expect(isMovieComingSoon({ id: 'm2', kind: 'movie', title: 'Dune', posterUri: '', released: true })).toBe(false);
      expect(
        isMovieComingSoon({
          id: 's1',
          kind: 'series',
          title: 'Future Show',
          posterUri: '',
          seasons: [
            {
              number: 1,
              title: 'S1',
              episodes: [{ id: 'ep1', number: 1, title: 'Ep 1', durationMs: 0, comingSoon: true }],
            },
          ],
        })
      ).toBe(true);
    });

    it('resolves resume, next (30s watched threshold), and start modes accurately', () => {
      const series: VodCatalogItem = {
        id: 'ser1',
        kind: 'series',
        title: 'Series',
        posterUri: '',
        seasons: [
          {
            number: 1,
            title: 'Season 1',
            episodes: [
              { id: 'ep1', number: 1, title: 'Ep 1', durationMs: 1_000_000 },
              { id: 'ep2', number: 2, title: 'Ep 2', durationMs: 1_000_000 },
            ],
          },
        ],
      };

      // Unwatched -> start ep1
      expect(resolveNextUpForShell(series, {})?.mode).toBe('start');

      // In progress (duration - 30_001ms = not yet watched) -> resume ep1
      const resumePos: SystemStateSnapshot['resumePositions'] = {
        'vod:ser1:ep1': {
          positionMs: 969_999,
          durationMs: 1_000_000,
          updatedAtMs: BASE_NOW_MS,
        },
      };
      const resumed = resolveNextUpForShell(series, resumePos);
      expect(resumed?.mode).toBe('resume');
      expect(resumed?.episode.id).toBe('ep1');
      expect(resumed?.resumePositionMs).toBe(969_999);

      // Exact watched boundary (duration - 30_000ms) -> advances to next ep2
      const watchedPos: SystemStateSnapshot['resumePositions'] = {
        'vod:ser1:ep1': {
          positionMs: 970_000,
          durationMs: 1_000_000,
          updatedAtMs: BASE_NOW_MS,
        },
      };
      const next = resolveNextUpForShell(series, watchedPos);
      expect(next?.mode).toBe('next');
      expect(next?.episode.id).toBe('ep2');
    });
  });

  describe('EPG merge, day filtering, chip normalization, and split EPG rows', () => {
    it('merges EPG slices by ID in ascending startMs order and filters by day offset', () => {
      const { startMs: todayStart } = getDayBoundsMs(0, BASE_NOW_MS);
      const existing: EpgProgram[] = [
        { id: 'p2', channelId: 'ch_1', title: 'Old P2', startMs: todayStart + 5 * HOUR_MS, endMs: todayStart + 6 * HOUR_MS, canArchive: true },
      ];
      const incoming: EpgProgram[] = [
        { id: 'p1', channelId: 'ch_1', title: 'P1', startMs: todayStart + 2 * HOUR_MS, endMs: todayStart + 3 * HOUR_MS, canArchive: true },
        { id: 'p2', channelId: 'ch_1', title: 'Updated P2', startMs: todayStart + 5 * HOUR_MS, endMs: todayStart + 6 * HOUR_MS, canArchive: true },
        { id: 'p_prev', channelId: 'ch_1', title: 'Yesterday', startMs: todayStart - 4 * HOUR_MS, endMs: todayStart - 2 * HOUR_MS, canArchive: true },
      ];

      const merged = mergeEpgPrograms(existing, incoming);
      expect(merged.map((p) => `${p.id}:${p.title}`)).toEqual([
        'p_prev:Yesterday',
        'p1:P1',
        'p2:Updated P2',
      ]);

      expect(filterProgramsByDay(merged, 0, BASE_NOW_MS).map((p) => p.id)).toEqual(['p1', 'p2']);
      expect(filterProgramsByDay(merged, 'yesterday', BASE_NOW_MS).map((p) => p.id)).toEqual(['p_prev']);
      expect(computeDayOffset(todayStart - 2 * HOUR_MS, BASE_NOW_MS)).toBe(-1);
    });

    it('normalizes Series and Shows "All" chips across locales and preserves Movies', () => {
      expect(
        normalizeSweetTvChips('series', 'ru', [
          { id: 'all', label: 'Все фильмы' },
          { id: 'drama', label: 'Драма' },
        ])
      ).toEqual([
        { id: 'all', label: 'Все сериалы' },
        { id: 'drama', label: 'Драма' },
      ]);

      expect(
        normalizeSweetTvChips('shows', 'en', [{ id: '0', label: 'All movies' }])[0]?.label
      ).toBe('All shows');

      expect(
        normalizeSweetTvChips('movies', 'ru', [{ id: 'all', label: 'Все фильмы' }])[0]?.label
      ).toBe('Все фильмы');

      expect(SWEETTV_CHANNEL_TABS.en.length).toBe(9);
      expect(getLocalizedSectionLabel('en', 'sweettv', 'channels')).toBe('TV Channels');
      expect(resolveHeroArtwork({ horizontalPoster: 'h.jpg', poster: 'p.jpg' })).toBe('h.jpg');
    });

    it('selects default guide cursor (live > archive > 0) and builds split EPG rows', () => {
      const ch = makeChannel();
      const progs: EpgProgram[] = [
        { id: 'a', channelId: ch.id, title: 'Archive', startMs: BASE_NOW_MS - 2 * HOUR_MS, endMs: BASE_NOW_MS - HOUR_MS, canArchive: true },
        { id: 'l', channelId: ch.id, title: 'Live Now', startMs: BASE_NOW_MS - 30 * 60_000, endMs: BASE_NOW_MS + 30 * 60_000, canArchive: true },
        { id: 'f', channelId: ch.id, title: 'Upcoming', startMs: BASE_NOW_MS + 30 * 60_000, endMs: BASE_NOW_MS + 2 * HOUR_MS, canArchive: true },
      ];
      const rows = progs.map((p) => classifyGuideProgram(p, ch, BASE_NOW_MS));
      expect(findDefaultGuideCursor(rows)).toBe(1);
      expect(findDefaultGuideCursor([rows[0], rows[2]])).toBe(0);
      expect(findDefaultGuideCursor([])).toBe(0);

      const splitRows = buildSplitEpgProgramRows(progs, ch, 'en', BASE_NOW_MS, () => '15:00', 6);
      expect(splitRows.map((r) => `${r.id}:${r.status}`)).toEqual([
        'a:archive',
        'l:live',
        'f:future',
      ]);
    });
  });
});
