import { describe, expect, it } from 'vitest';
import {
  DICTIONARIES,
  SECTION_TRANSLATION_KEYS,
  pluralize,
  t,
  tSection,
  validateTranslations,
} from '../src/i18n.js';

describe('i18n & Slavic pluralization', () => {
  it('passes full parity, placeholder, and length-budget validation across ru, uk, en', () => {
    const result = validateTranslations();
    expect(result.errors).toEqual([]);
    expect(result.valid).toBe(true);
  });

  it('pluralizes Russian and Ukrainian (one|few|many) and English (one|other) accurately', () => {
    const ruForms = DICTIONARIES.ru['sweettv.channelsCount'];
    expect(pluralize('ru', 0, ruForms)).toBe('0 каналов');
    expect(pluralize('ru', 1, ruForms)).toBe('1 канал');
    expect(pluralize('ru', 2, ruForms)).toBe('2 канала');
    expect(pluralize('ru', 4, ruForms)).toBe('4 канала');
    expect(pluralize('ru', 5, ruForms)).toBe('5 каналов');
    expect(pluralize('ru', 11, ruForms)).toBe('11 каналов');
    expect(pluralize('ru', 12, ruForms)).toBe('12 каналов');
    expect(pluralize('ru', 14, ruForms)).toBe('14 каналов');
    expect(pluralize('ru', 21, ruForms)).toBe('21 канал');
    expect(pluralize('ru', 22, ruForms)).toBe('22 канала');
    expect(pluralize('ru', 25, ruForms)).toBe('25 каналов');
    expect(pluralize('ru', 101, ruForms)).toBe('101 канал');
    expect(pluralize('ru', 111, ruForms)).toBe('111 каналов');

    const ukForms = DICTIONARIES.uk['sweettv.channelsCount'];
    expect(pluralize('uk', 0, ukForms)).toBe('0 каналів');
    expect(pluralize('uk', 1, ukForms)).toBe('1 канал');
    expect(pluralize('uk', 2, ukForms)).toBe('2 канали');
    expect(pluralize('uk', 4, ukForms)).toBe('4 канали');
    expect(pluralize('uk', 5, ukForms)).toBe('5 каналів');
    expect(pluralize('uk', 11, ukForms)).toBe('11 каналів');
    expect(pluralize('uk', 12, ukForms)).toBe('12 каналів');
    expect(pluralize('uk', 21, ukForms)).toBe('21 канал');
    expect(pluralize('uk', 22, ukForms)).toBe('22 канали');
    expect(pluralize('uk', 25, ukForms)).toBe('25 каналів');
    expect(pluralize('uk', 101, ukForms)).toBe('101 канал');
    expect(pluralize('uk', 111, ukForms)).toBe('111 каналів');

    const enForms = DICTIONARIES.en['sweettv.channelsCount'];
    expect(pluralize('en', 0, enForms)).toBe('0 channels');
    expect(pluralize('en', 1, enForms)).toBe('1 channel');
    expect(pluralize('en', 2, enForms)).toBe('2 channels');
  });

  it('interpolates parameters and plural keys via t()', () => {
    expect(t('ru', 'player.behindLive', { lag: '-1:19:27' })).toBe('-1:19:27 от эфира');
    expect(t('uk', 'sweettv.channelsCount', { n: 24 })).toBe('24 канали');
    expect(t('en', 'player.nextAt', { time: '21:30', title: 'News' })).toBe('Next at 21:30: News');
  });

  it('translates all 13 SWEET.TV and YouTube section IDs across ru, uk, en', () => {
    const expectedIds = [
      'channels',
      'movies',
      'series',
      'shows',
      'favourites',
      'continue',
      'search',
      'recommendations',
      'subscriptions',
      'watch_later',
      'history',
      'playlists',
      'trending',
    ] as const;

    for (const id of expectedIds) {
      expect(SECTION_TRANSLATION_KEYS[id]).toBeDefined();
      for (const locale of ['ru', 'uk', 'en'] as const) {
        const label = tSection(locale, id);
        expect(label.trim().length).toBeGreaterThan(0);
        expect(label.length).toBeLessThanOrEqual(28);
      }
    }
    expect(tSection('ru', 'channels')).toBe('ТВ-каналы');
    expect(tSection('uk', 'watch_later')).toBe('Дивитись пізніше');
    expect(tSection('en', 'trending')).toBe('Trending');
  });
});
