import { describe, expect, it } from 'vitest';
import type {
  ClientCommand,
  CoreEvent,
  NavigationKey,
  PlaybackSpeed,
  SceneOp,
  TvOsHostEvent,
} from '../src/types.js';

/**
 * Strict runtime wire-contract validator mirroring `core/crates/tvos-protocol/src/types.rs`.
 * Enforces exact Rust serde tag names, camelCase/snake_case field names, enum domains,
 * required fields, and unknown-field rejection (`additionalProperties: false`).
 */

class WireContractError extends Error {
  readonly path: string;
  constructor(path: string, message: string) {
    super(`${path}: ${message}`);
    this.name = 'WireContractError';
    this.path = path;
  }
}

type JsonObject = Record<string, unknown>;

const LOCALES = new Set(['ru', 'uk', 'en']);
const PLAYBACK_MODES = new Set(['idle', 'live', 'archive', 'vod']);
const PLAYBACK_SPEEDS = new Set([1, 1.25, 1.5, 2]);
const ABR_CAPS = new Set(['720p', '1080p', 'unlimited']);
const CAST_OWNERS = new Set(['shell', 'airplay', 'miracast', 'webapp', 'standby']);
const AUDIO_OUTPUTS = new Set(['hdmi', 'headphones']);
const CEC_POWER_STATES = new Set(['on', 'standby', 'unknown']);
const SOURCE_APPS = new Set(['sweettv', 'youtube']);
const VOD_KINDS = new Set([
  'movie',
  'series',
  'show_tv',
  'show_vod',
  'youtube_video',
  'youtube_playlist',
  'youtube_channel',
]);
const MEDIA_REF_KINDS = new Set(['channel', 'archive', 'vod', 'youtube']);
const ONBOARDING_FLOWS = new Set(['signin', 'keys']);
const ONBOARDING_STATES = new Set(['active', 'done', 'failed', 'cancelled']);
const CHIP_STATES = new Set(['done', 'now', 'todo']);
const ITEM_STATES = new Set(['ok', 'wait']);
const WEB_APP_NAMES = new Set(['netflix', 'disney', 'prime', 'max']);
const YT_HAS_CHANNEL = new Set(['yes', 'no', 'unknown']);
const NETWORK_KINDS = new Set(['wifi', 'ethernet']);
const COMMAND_ERROR_CODES = new Set([
  'STREAM_UNAVAILABLE',
  'OUT_OF_WINDOW',
  'DRM_FAILED',
  'INVALID_COMMAND',
  'CEC_UNAVAILABLE',
]);
const NAVIGATION_KEYS = new Set<NavigationKey>([
  'UP',
  'DOWN',
  'LEFT',
  'RIGHT',
  'OK',
  'BACK',
  'HOME',
  'PLAY_PAUSE',
  'MUTE',
  'MENU',
  'INFO',
  'PREV',
  'NEXT',
]);
const PREVIEW_FPS = new Set([10, 15]);
const CONTENT_SOURCES = new Set(['vod', 'youtube']);
const STEP_DIRECTIONS = new Set(['prev', 'next']);
const SEARCH_KINDS = new Set(['video', 'channel', 'playlist', 'live']);
const CAST_ACTIONS = new Set(['launch_webapp', 'return_shell', 'stop_cast']);
const CEC_ACTIONS = new Set(['standby', 'wake']);
const ONBOARDING_ACTIONS = new Set([
  'start',
  'cancel',
  'renew',
  'step_next',
  'tick_toggle',
  'keys_validated',
  'sign_out',
]);
const MOCK_FAULTS = new Set(['next_command_error', 'latency_ms', 'clear']);

function assertObject(val: unknown, path: string): JsonObject {
  if (val === null || typeof val !== 'object' || Array.isArray(val)) {
    throw new WireContractError(path, 'expected JSON object');
  }
  return val as JsonObject;
}

function assertAllowedKeys(obj: JsonObject, allowed: ReadonlySet<string>, path: string): void {
  for (const key of Object.keys(obj)) {
    if (!allowed.has(key)) {
      throw new WireContractError(`${path}.${key}`, `unknown wire field "${key}"`);
    }
  }
}

function assertString(val: unknown, path: string): string {
  if (typeof val !== 'string') {
    throw new WireContractError(path, `expected string, got ${typeof val}`);
  }
  return val;
}

function assertBoolean(val: unknown, path: string): boolean {
  if (typeof val !== 'boolean') {
    throw new WireContractError(path, `expected boolean, got ${typeof val}`);
  }
  return val;
}

function assertFiniteNumber(val: unknown, path: string): number {
  if (typeof val !== 'number' || !Number.isFinite(val)) {
    throw new WireContractError(path, `expected finite number, got ${String(val)}`);
  }
  return val;
}

function assertNonNegInt(val: unknown, path: string): number {
  if (typeof val !== 'number' || !Number.isInteger(val) || val < 0) {
    throw new WireContractError(path, `expected non-negative integer, got ${String(val)}`);
  }
  return val;
}

function assertEnum<T extends string>(val: unknown, allowed: ReadonlySet<string>, path: string): T {
  const s = assertString(val, path);
  if (!allowed.has(s)) {
    throw new WireContractError(path, `invalid enum value "${s}"`);
  }
  return s as T;
}

function assertOptional(
  obj: JsonObject,
  key: string,
  check: (v: unknown, p: string) => void,
  path: string
): void {
  if (obj[key] !== undefined) {
    check(obj[key], `${path}.${key}`);
  }
}

function assertLocalizedText(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(obj, new Set(['tv', 'phone']), path);
  assertString(obj.tv, `${path}.tv`);
  assertString(obj.phone, `${path}.phone`);
}

function assertTimelineWindow(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(obj, new Set(['minSeekMs', 'maxSeekMs', 'seekable']), path);
  assertFiniteNumber(obj.minSeekMs, `${path}.minSeekMs`);
  assertFiniteNumber(obj.maxSeekMs, `${path}.maxSeekMs`);
  assertBoolean(obj.seekable, `${path}.seekable`);
}

const PLAYER_SNAPSHOT_KEYS = new Set([
  'serverTimeMs',
  'lastAckTxId',
  'mode',
  'channelId',
  'contentId',
  'paused',
  'speed',
  'positionMs',
  'bufferedAheadMs',
  'window',
  'sourceApp',
  'programId',
  'episodeId',
  'title',
  'posterUri',
  'volume',
  'muted',
  'abrCap',
  'drmProtected',
]);

function assertPlayerSnapshot(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(obj, PLAYER_SNAPSHOT_KEYS, path);
  assertFiniteNumber(obj.serverTimeMs, `${path}.serverTimeMs`);
  assertNonNegInt(obj.lastAckTxId, `${path}.lastAckTxId`);
  assertEnum(obj.mode, PLAYBACK_MODES, `${path}.mode`);
  if (obj.channelId !== null) assertString(obj.channelId, `${path}.channelId`);
  if (obj.contentId !== null) assertString(obj.contentId, `${path}.contentId`);
  assertBoolean(obj.paused, `${path}.paused`);
  assertFiniteNumber(obj.speed, `${path}.speed`);
  assertFiniteNumber(obj.positionMs, `${path}.positionMs`);
  assertFiniteNumber(obj.bufferedAheadMs, `${path}.bufferedAheadMs`);
  assertTimelineWindow(obj.window, `${path}.window`);
  assertOptional(obj, 'sourceApp', (v, p) => { if (v !== null) assertEnum(v, SOURCE_APPS, p); }, path);
  assertOptional(obj, 'programId', (v, p) => { if (v !== null) assertString(v, p); }, path);
  assertOptional(obj, 'episodeId', (v, p) => { if (v !== null) assertString(v, p); }, path);
  assertOptional(obj, 'title', (v, p) => { if (v !== null) assertString(v, p); }, path);
  assertOptional(obj, 'posterUri', (v, p) => { if (v !== null) assertString(v, p); }, path);
  assertOptional(
    obj,
    'volume',
    (v, p) => {
      const n = assertNonNegInt(v, p);
      if (n > 100) throw new WireContractError(p, `volume ${n} exceeds 100`);
    },
    path
  );
  assertOptional(obj, 'muted', assertBoolean, path);
  assertOptional(obj, 'abrCap', (v, p) => assertEnum(v, ABR_CAPS, p), path);
  assertOptional(obj, 'drmProtected', assertBoolean, path);
}

function assertChannelSummary(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(
    obj,
    new Set(['id', 'number', 'title', 'logoUri', 'archiveHours', 'categories', 'favourite']),
    path
  );
  assertString(obj.id, `${path}.id`);
  assertNonNegInt(obj.number, `${path}.number`);
  assertString(obj.title, `${path}.title`);
  assertString(obj.logoUri, `${path}.logoUri`);
  assertNonNegInt(obj.archiveHours, `${path}.archiveHours`);
  assertOptional(
    obj,
    'categories',
    (v, p) => {
      if (!Array.isArray(v)) throw new WireContractError(p, 'expected array');
      v.forEach((c, i) => assertString(c, `${p}[${i}]`));
    },
    path
  );
  assertOptional(obj, 'favourite', assertBoolean, path);
}

function assertEpgProgram(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(
    obj,
    new Set(['id', 'channelId', 'title', 'subtitle', 'startMs', 'endMs', 'posterUri', 'canArchive']),
    path
  );
  assertString(obj.id, `${path}.id`);
  assertString(obj.channelId, `${path}.channelId`);
  assertString(obj.title, `${path}.title`);
  assertOptional(obj, 'subtitle', assertString, path);
  assertFiniteNumber(obj.startMs, `${path}.startMs`);
  assertFiniteNumber(obj.endMs, `${path}.endMs`);
  assertOptional(obj, 'posterUri', assertString, path);
  assertOptional(obj, 'canArchive', assertBoolean, path);
}

const VOD_ITEM_KEYS = new Set([
  'id',
  'kind',
  'title',
  'subtitle',
  'description',
  'posterUri',
  'bannerUri',
  'durationMs',
  'year',
  'imdb',
  'channelTitle',
  'publishedMs',
  'viewCount',
  'isLive',
  'episodeCount',
  'favourite',
  'seasons',
  'channelId',
  'startMs',
]);

function assertVodCatalogItem(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(obj, VOD_ITEM_KEYS, path);
  assertString(obj.id, `${path}.id`);
  assertEnum(obj.kind, VOD_KINDS, `${path}.kind`);
  assertString(obj.title, `${path}.title`);
  assertOptional(obj, 'subtitle', assertString, path);
  assertOptional(obj, 'description', assertString, path);
  assertString(obj.posterUri, `${path}.posterUri`);
  assertOptional(obj, 'bannerUri', assertString, path);
  assertOptional(obj, 'durationMs', assertFiniteNumber, path);
  assertOptional(obj, 'year', assertNonNegInt, path);
  assertOptional(obj, 'imdb', assertFiniteNumber, path);
  assertOptional(obj, 'channelTitle', assertString, path);
  assertOptional(obj, 'publishedMs', assertFiniteNumber, path);
  assertOptional(obj, 'viewCount', assertNonNegInt, path);
  assertOptional(obj, 'isLive', assertBoolean, path);
  assertOptional(obj, 'episodeCount', assertNonNegInt, path);
  assertOptional(obj, 'favourite', assertBoolean, path);
  assertOptional(
    obj,
    'seasons',
    (v, p) => {
      if (!Array.isArray(v)) throw new WireContractError(p, 'expected array');
      v.forEach((s, si) => {
        const sObj = assertObject(s, `${p}[${si}]`);
        assertAllowedKeys(sObj, new Set(['number', 'title', 'episodes']), `${p}[${si}]`);
        assertNonNegInt(sObj.number, `${p}[${si}].number`);
        assertString(sObj.title, `${p}[${si}].title`);
        if (!Array.isArray(sObj.episodes)) {
          throw new WireContractError(`${p}[${si}].episodes`, 'expected array');
        }
        sObj.episodes.forEach((ep, ei) => {
          const epPath = `${p}[${si}].episodes[${ei}]`;
          const epObj = assertObject(ep, epPath);
          assertAllowedKeys(
            epObj,
            new Set(['id', 'number', 'title', 'durationMs', 'posterUri', 'comingSoon']),
            epPath
          );
          assertString(epObj.id, `${epPath}.id`);
          assertNonNegInt(epObj.number, `${epPath}.number`);
          assertString(epObj.title, `${epPath}.title`);
          assertFiniteNumber(epObj.durationMs, `${epPath}.durationMs`);
          assertOptional(epObj, 'posterUri', assertString, epPath);
          assertOptional(epObj, 'comingSoon', assertBoolean, epPath);
        });
      });
    },
    path
  );
  assertOptional(obj, 'channelId', assertString, path);
  assertOptional(obj, 'startMs', assertFiniteNumber, path);
}

function assertCatalogMetaOptions(val: unknown, path: string): void {
  if (!Array.isArray(val)) throw new WireContractError(path, 'expected array');
  val.forEach((opt, i) => {
    const o = assertObject(opt, `${path}[${i}]`);
    assertAllowedKeys(o, new Set(['id', 'label']), `${path}[${i}]`);
    assertString(o.id, `${path}[${i}].id`);
    assertString(o.label, `${path}[${i}].label`);
  });
}

function assertQuickResumeCapsule(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(
    obj,
    new Set([
      'appId',
      'section',
      'filter',
      'focusKey',
      'scrollIndex',
      'navStack',
      'mediaRef',
      'snapshotUri',
      'updatedAtMs',
    ]),
    path
  );
  assertEnum(obj.appId, SOURCE_APPS, `${path}.appId`);
  assertString(obj.section, `${path}.section`);
  assertString(obj.filter, `${path}.filter`);
  assertString(obj.focusKey, `${path}.focusKey`);
  assertNonNegInt(obj.scrollIndex, `${path}.scrollIndex`);
  if (!Array.isArray(obj.navStack)) throw new WireContractError(`${path}.navStack`, 'expected array');
  obj.navStack.forEach((entry, i) => {
    const e = assertObject(entry, `${path}.navStack[${i}]`);
    assertAllowedKeys(e, new Set(['key', 'title']), `${path}.navStack[${i}]`);
    assertString(e.key, `${path}.navStack[${i}].key`);
    assertString(e.title, `${path}.navStack[${i}].title`);
  });
  assertOptional(
    obj,
    'mediaRef',
    (v, p) => {
      if (v === null) return;
      const m = assertObject(v, p);
      assertAllowedKeys(m, new Set(['kind', 'id', 'positionMs']), p);
      assertEnum(m.kind, MEDIA_REF_KINDS, `${p}.kind`);
      assertString(m.id, `${p}.id`);
      assertFiniteNumber(m.positionMs, `${p}.positionMs`);
    },
    path
  );
  assertOptional(obj, 'snapshotUri', assertString, path);
  assertFiniteNumber(obj.updatedAtMs, `${path}.updatedAtMs`);
}

function assertCastStateSnapshot(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(obj, new Set(['owner', 'deviceName', 'pinCode', 'appName', 'sinceMs']), path);
  assertEnum(obj.owner, CAST_OWNERS, `${path}.owner`);
  assertOptional(obj, 'deviceName', assertString, path);
  assertOptional(obj, 'pinCode', assertString, path);
  assertOptional(obj, 'appName', (v, p) => assertEnum(v, WEB_APP_NAMES, p), path);
  assertFiniteNumber(obj.sinceMs, `${path}.sinceMs`);
}

function assertOnboardingDoc(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(
    obj,
    new Set([
      'v',
      'service',
      'flow',
      'state',
      'kicker',
      'title',
      'step',
      'steps',
      'code',
      'link',
      'hint',
      'warn',
      'chips',
      'items',
      'round',
      'rounds',
      'expiresMs',
    ]),
    path
  );
  if (obj.v !== 1) throw new WireContractError(`${path}.v`, `expected v=1, got ${String(obj.v)}`);
  assertEnum(obj.service, SOURCE_APPS, `${path}.service`);
  assertEnum(obj.flow, ONBOARDING_FLOWS, `${path}.flow`);
  assertEnum(obj.state, ONBOARDING_STATES, `${path}.state`);
  assertOptional(obj, 'kicker', assertLocalizedText, path);
  assertLocalizedText(obj.title, `${path}.title`);
  assertNonNegInt(obj.step, `${path}.step`);
  if (!Array.isArray(obj.steps)) throw new WireContractError(`${path}.steps`, 'expected array');
  obj.steps.forEach((s, i) => {
    const step = assertObject(s, `${path}.steps[${i}]`);
    assertAllowedKeys(step, new Set(['id', 'tv', 'phone']), `${path}.steps[${i}]`);
    assertString(step.id, `${path}.steps[${i}].id`);
    assertString(step.tv, `${path}.steps[${i}].tv`);
    assertString(step.phone, `${path}.steps[${i}].phone`);
  });
  assertOptional(obj, 'code', assertString, path);
  assertOptional(obj, 'link', assertString, path);
  assertOptional(obj, 'hint', assertLocalizedText, path);
  assertOptional(obj, 'warn', assertLocalizedText, path);
  assertOptional(
    obj,
    'chips',
    (v, p) => {
      if (!Array.isArray(v)) throw new WireContractError(p, 'expected array');
      v.forEach((row, ri) => {
        if (!Array.isArray(row)) throw new WireContractError(`${p}[${ri}]`, 'expected array');
        row.forEach((chip, ci) => {
          const c = assertObject(chip, `${p}[${ri}][${ci}]`);
          assertAllowedKeys(c, new Set(['t', 's']), `${p}[${ri}][${ci}]`);
          assertString(c.t, `${p}[${ri}][${ci}].t`);
          assertEnum(c.s, CHIP_STATES, `${p}[${ri}][${ci}].s`);
        });
      });
    },
    path
  );
  assertOptional(
    obj,
    'items',
    (v, p) => {
      if (!Array.isArray(v)) throw new WireContractError(p, 'expected array');
      v.forEach((item, ii) => {
        const itObj = assertObject(item, `${p}[${ii}]`);
        assertAllowedKeys(itObj, new Set(['id', 'label', 's']), `${p}[${ii}]`);
        assertString(itObj.id, `${p}[${ii}].id`);
        assertString(itObj.label, `${p}[${ii}].label`);
        assertEnum(itObj.s, ITEM_STATES, `${p}[${ii}].s`);
      });
    },
    path
  );
  assertOptional(obj, 'round', assertNonNegInt, path);
  assertOptional(obj, 'rounds', assertNonNegInt, path);
  assertFiniteNumber(obj.expiresMs, `${path}.expiresMs`);
}

function assertSystemStateSnapshot(val: unknown, path: string): void {
  const obj = assertObject(val, path);
  assertAllowedKeys(
    obj,
    new Set([
      'lang',
      'audioOut',
      'cecState',
      'qualityCap',
      'favourites',
      'resumePositions',
      'ytKeysConfigured',
      'ytSignedIn',
      'ytProfiles',
      'activeYtProfileId',
      'ytHasChannel',
      'sweettvSignedIn',
      'deviceIp',
      'networkKind',
    ]),
    path
  );
  assertEnum(obj.lang, LOCALES, `${path}.lang`);
  assertEnum(obj.audioOut, AUDIO_OUTPUTS, `${path}.audioOut`);
  assertEnum(obj.cecState, CEC_POWER_STATES, `${path}.cecState`);
  assertEnum(obj.qualityCap, ABR_CAPS, `${path}.qualityCap`);
  if (!Array.isArray(obj.favourites)) throw new WireContractError(`${path}.favourites`, 'expected array');
  obj.favourites.forEach((f, i) => assertString(f, `${path}.favourites[${i}]`));
  const resumes = assertObject(obj.resumePositions, `${path}.resumePositions`);
  for (const [k, v] of Object.entries(resumes)) {
    const r = assertObject(v, `${path}.resumePositions.${k}`);
    assertAllowedKeys(r, new Set(['positionMs', 'durationMs', 'updatedAtMs']), `${path}.resumePositions.${k}`);
    assertFiniteNumber(r.positionMs, `${path}.resumePositions.${k}.positionMs`);
    assertFiniteNumber(r.durationMs, `${path}.resumePositions.${k}.durationMs`);
    assertFiniteNumber(r.updatedAtMs, `${path}.resumePositions.${k}.updatedAtMs`);
  }
  assertBoolean(obj.ytKeysConfigured, `${path}.ytKeysConfigured`);
  assertBoolean(obj.ytSignedIn, `${path}.ytSignedIn`);
  assertOptional(
    obj,
    'ytProfiles',
    (v, p) => {
      if (!Array.isArray(v)) throw new WireContractError(p, 'expected array');
      v.forEach((prof, i) => {
        const pr = assertObject(prof, `${p}[${i}]`);
        assertAllowedKeys(pr, new Set(['id', 'name', 'avatarColor']), `${p}[${i}]`);
        assertString(pr.id, `${p}[${i}].id`);
        assertString(pr.name, `${p}[${i}].name`);
        assertOptional(pr, 'avatarColor', assertString, `${p}[${i}]`);
      });
    },
    path
  );
  assertOptional(
    obj,
    'activeYtProfileId',
    (v, p) => {
      if (v !== null) assertString(v, p);
    },
    path
  );
  assertOptional(obj, 'ytHasChannel', (v, p) => assertEnum(v, YT_HAS_CHANNEL, p), path);
  assertBoolean(obj.sweettvSignedIn, `${path}.sweettvSignedIn`);
  assertString(obj.deviceIp, `${path}.deviceIp`);
  assertEnum(obj.networkKind, NETWORK_KINDS, `${path}.networkKind`);
}

function parseRawJson(raw: string): unknown {
  if (raw.charCodeAt(0) === 0xfeff) {
    throw new WireContractError('$', 'UTF-8 BOM prefix is forbidden on wire JSON');
  }
  try {
    return JSON.parse(raw);
  } catch (err) {
    throw new WireContractError('$', `invalid JSON: ${(err as Error).message}`);
  }
}

function parseCoreEventWire(raw: string): CoreEvent {
  const obj = assertObject(parseRawJson(raw), '$');
  const tag = assertString(obj.type, '$.type');

  switch (tag) {
    case 'WELCOME':
      assertAllowedKeys(obj, new Set(['type', 'protocolVersion', 'player', 'channels']), '$');
      if (obj.protocolVersion !== 1) {
        throw new WireContractError('$.protocolVersion', `expected 1, got ${String(obj.protocolVersion)}`);
      }
      assertPlayerSnapshot(obj.player, '$.player');
      if (!Array.isArray(obj.channels)) throw new WireContractError('$.channels', 'expected array');
      obj.channels.forEach((c, i) => assertChannelSummary(c, `$.channels[${i}]`));
      break;
    case 'PLAYER_STATE':
      assertAllowedKeys(obj, new Set(['type', 'player']), '$');
      assertPlayerSnapshot(obj.player, '$.player');
      break;
    case 'EPG_SLICE':
      assertAllowedKeys(
        obj,
        new Set(['type', 'channelId', 'programs', 'requestId', 'stale', 'revalidating', 'fetchedAtMs']),
        '$'
      );
      assertString(obj.channelId, '$.channelId');
      if (!Array.isArray(obj.programs)) throw new WireContractError('$.programs', 'expected array');
      obj.programs.forEach((p, i) => assertEpgProgram(p, `$.programs[${i}]`));
      assertOptional(obj, 'requestId', assertNonNegInt, '$');
      assertOptional(obj, 'stale', assertBoolean, '$');
      assertOptional(obj, 'revalidating', assertBoolean, '$');
      assertOptional(obj, 'fetchedAtMs', assertFiniteNumber, '$');
      break;
    case 'COMMAND_ERROR':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'code', 'message']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.code, COMMAND_ERROR_CODES, '$.code');
      assertString(obj.message, '$.message');
      break;
    case 'CATALOG_SLICE':
      assertAllowedKeys(
        obj,
        new Set([
          'type',
          'source',
          'section',
          'folderId',
          'requestId',
          'filter',
          'sort',
          'query',
          'stale',
          'revalidating',
          'fetchedAtMs',
          'items',
          'total',
          'offset',
          'genres',
          'sortModes',
          'categories',
        ]),
        '$'
      );
      assertEnum(obj.source, SOURCE_APPS, '$.source');
      assertString(obj.section, '$.section');
      assertOptional(obj, 'folderId', assertString, '$');
      assertOptional(obj, 'requestId', assertNonNegInt, '$');
      assertOptional(obj, 'filter', assertString, '$');
      assertOptional(obj, 'sort', assertString, '$');
      assertOptional(obj, 'query', assertString, '$');
      assertOptional(obj, 'stale', assertBoolean, '$');
      assertOptional(obj, 'revalidating', assertBoolean, '$');
      assertOptional(obj, 'fetchedAtMs', assertFiniteNumber, '$');
      if (!Array.isArray(obj.items)) throw new WireContractError('$.items', 'expected array');
      obj.items.forEach((itObj, i) => assertVodCatalogItem(itObj, `$.items[${i}]`));
      assertNonNegInt(obj.total, '$.total');
      assertNonNegInt(obj.offset, '$.offset');
      assertOptional(obj, 'genres', assertCatalogMetaOptions, '$');
      assertOptional(obj, 'sortModes', assertCatalogMetaOptions, '$');
      assertOptional(obj, 'categories', assertCatalogMetaOptions, '$');
      break;
    case 'QUICK_RESUME_LIST':
      assertAllowedKeys(obj, new Set(['type', 'capsules']), '$');
      if (!Array.isArray(obj.capsules)) throw new WireContractError('$.capsules', 'expected array');
      obj.capsules.forEach((c, i) => assertQuickResumeCapsule(c, `$.capsules[${i}]`));
      break;
    case 'CAST_STATE':
      assertAllowedKeys(obj, new Set(['type', 'cast']), '$');
      assertCastStateSnapshot(obj.cast, '$.cast');
      break;
    case 'ONBOARDING_STATE':
      assertAllowedKeys(obj, new Set(['type', 'docs']), '$');
      if (!Array.isArray(obj.docs)) throw new WireContractError('$.docs', 'expected array');
      obj.docs.forEach((d, i) => assertOnboardingDoc(d, `$.docs[${i}]`));
      break;
    case 'SYSTEM_STATE':
      assertAllowedKeys(obj, new Set(['type', 'system']), '$');
      assertSystemStateSnapshot(obj.system, '$.system');
      break;
    case 'VOD_DETAIL':
      assertAllowedKeys(
        obj,
        new Set(['type', 'txId', 'appId', 'item', 'stale', 'revalidating', 'fetchedAtMs']),
        '$'
      );
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.appId, SOURCE_APPS, '$.appId');
      assertVodCatalogItem(obj.item, '$.item');
      assertOptional(obj, 'stale', assertBoolean, '$');
      assertOptional(obj, 'revalidating', assertBoolean, '$');
      assertOptional(obj, 'fetchedAtMs', assertFiniteNumber, '$');
      break;
    case 'TEXT_INPUT':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'text', 'submit']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertString(obj.text, '$.text');
      assertBoolean(obj.submit, '$.submit');
      break;
    default:
      throw new WireContractError('$.type', `unknown CoreEvent tag "${tag}"`);
  }

  return obj as unknown as CoreEvent;
}

function parseClientCommandWire(raw: string): ClientCommand {
  const obj = assertObject(parseRawJson(raw), '$');
  const tag = assertString(obj.type, '$.type');

  switch (tag) {
    case 'PLAY_CHANNEL':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'channelId', 'startTimestampMs']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertString(obj.channelId, '$.channelId');
      assertOptional(obj, 'startTimestampMs', assertFiniteNumber, '$');
      break;
    case 'SEEK_TO':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'targetMs']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertFiniteNumber(obj.targetMs, '$.targetMs');
      break;
    case 'SET_PAUSED':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'paused']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertBoolean(obj.paused, '$.paused');
      break;
    case 'SET_SPEED':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'speed']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      if (typeof obj.speed !== 'number' || !PLAYBACK_SPEEDS.has(obj.speed)) {
        throw new WireContractError('$.speed', `invalid playback speed ${String(obj.speed)}`);
      }
      break;
    case 'SUBSCRIBE_EPG':
      assertAllowedKeys(obj, new Set(['type', 'requestId', 'channelIds', 'fromMs', 'toMs']), '$');
      assertOptional(obj, 'requestId', assertNonNegInt, '$');
      if (!Array.isArray(obj.channelIds)) throw new WireContractError('$.channelIds', 'expected array');
      obj.channelIds.forEach((id, i) => assertString(id, `$.channelIds[${i}]`));
      assertFiniteNumber(obj.fromMs, '$.fromMs');
      assertFiniteNumber(obj.toMs, '$.toMs');
      break;
    case 'KEY_INPUT':
      assertAllowedKeys(obj, new Set(['type', 'key', 'repeat']), '$');
      assertEnum(obj.key, NAVIGATION_KEYS, '$.key');
      assertBoolean(obj.repeat, '$.repeat');
      break;
    case 'SET_PREVIEW_STREAM':
      assertAllowedKeys(obj, new Set(['type', 'enabled', 'fps']), '$');
      assertBoolean(obj.enabled, '$.enabled');
      assertOptional(
        obj,
        'fps',
        (v, p) => {
          if (typeof v !== 'number' || !PREVIEW_FPS.has(v)) {
            throw new WireContractError(p, `invalid preview fps ${String(v)}`);
          }
        },
        '$'
      );
      break;
    case 'PLAY_CONTENT':
      assertAllowedKeys(
        obj,
        new Set(['type', 'txId', 'source', 'contentId', 'episodeId', 'startOffsetMs']),
        '$'
      );
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.source, CONTENT_SOURCES, '$.source');
      assertString(obj.contentId, '$.contentId');
      assertOptional(obj, 'episodeId', assertString, '$');
      assertOptional(obj, 'startOffsetMs', assertFiniteNumber, '$');
      break;
    case 'STEP_PROGRAM':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'direction']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.direction, STEP_DIRECTIONS, '$.direction');
      break;
    case 'STOP_PLAYBACK':
      assertAllowedKeys(obj, new Set(['type', 'txId']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      break;
    case 'SET_VOLUME':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'volume', 'delta', 'muted']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertOptional(obj, 'volume', assertFiniteNumber, '$');
      assertOptional(obj, 'delta', assertFiniteNumber, '$');
      assertOptional(obj, 'muted', assertBoolean, '$');
      break;
    case 'TOGGLE_FAVOURITE':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'favKey']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertString(obj.favKey, '$.favKey');
      break;
    case 'SAVE_QUICK_RESUME':
      assertAllowedKeys(obj, new Set(['type', 'capsule']), '$');
      assertQuickResumeCapsule(obj.capsule, '$.capsule');
      break;
    case 'LOAD_CATALOG':
      assertAllowedKeys(
        obj,
        new Set([
          'type',
          'requestId',
          'source',
          'section',
          'folderId',
          'filter',
          'sort',
          'query',
          'searchKind',
          'offset',
          'limit',
        ]),
        '$'
      );
      assertOptional(obj, 'requestId', assertNonNegInt, '$');
      assertEnum(obj.source, SOURCE_APPS, '$.source');
      assertString(obj.section, '$.section');
      assertOptional(obj, 'folderId', assertString, '$');
      assertOptional(obj, 'filter', assertString, '$');
      assertOptional(obj, 'sort', assertString, '$');
      assertOptional(obj, 'query', assertString, '$');
      assertOptional(obj, 'searchKind', (v, p) => assertEnum(v, SEARCH_KINDS, p), '$');
      assertOptional(obj, 'offset', assertNonNegInt, '$');
      assertOptional(obj, 'limit', assertNonNegInt, '$');
      break;
    case 'CAST_CONTROL':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'action', 'appName']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.action, CAST_ACTIONS, '$.action');
      assertOptional(obj, 'appName', (v, p) => assertEnum(v, WEB_APP_NAMES, p), '$');
      break;
    case 'CEC_CONTROL':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'action']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.action, CEC_ACTIONS, '$.action');
      break;
    case 'ONBOARDING_ACTION':
      assertAllowedKeys(
        obj,
        new Set([
          'type',
          'txId',
          'service',
          'flow',
          'action',
          'step',
          'tickId',
          'checks',
          'credentials',
        ]),
        '$'
      );
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.service, SOURCE_APPS, '$.service');
      assertEnum(obj.flow, ONBOARDING_FLOWS, '$.flow');
      assertEnum(obj.action, ONBOARDING_ACTIONS, '$.action');
      assertOptional(obj, 'step', assertNonNegInt, '$');
      assertOptional(obj, 'tickId', assertString, '$');
      assertOptional(
        obj,
        'checks',
        (v, p) => {
          const c = assertObject(v, p);
          assertAllowedKeys(c, new Set(['key', 'clientId', 'secret']), p);
          assertBoolean(c.key, `${p}.key`);
          assertBoolean(c.clientId, `${p}.clientId`);
          assertBoolean(c.secret, `${p}.secret`);
        },
        '$'
      );
      assertOptional(
        obj,
        'credentials',
        (v, p) => {
          const c = assertObject(v, p);
          assertAllowedKeys(c, new Set(['apiKey', 'clientId', 'clientSecret']), p);
          assertString(c.apiKey, `${p}.apiKey`);
          assertString(c.clientId, `${p}.clientId`);
          assertString(c.clientSecret, `${p}.clientSecret`);
        },
        '$'
      );
      break;
    case 'SET_SYSTEM_PREF':
      assertAllowedKeys(
        obj,
        new Set(['type', 'txId', 'lang', 'audioOut', 'qualityCap', 'activeYtProfileId']),
        '$'
      );
      assertNonNegInt(obj.txId, '$.txId');
      assertOptional(obj, 'lang', (v, p) => assertEnum(v, LOCALES, p), '$');
      assertOptional(obj, 'audioOut', (v, p) => assertEnum(v, AUDIO_OUTPUTS, p), '$');
      assertOptional(obj, 'qualityCap', (v, p) => assertEnum(v, ABR_CAPS, p), '$');
      assertOptional(obj, 'activeYtProfileId', assertString, '$');
      break;
    case 'INJECT_MOCK_FAULT':
      assertAllowedKeys(obj, new Set(['type', 'fault', 'code', 'latencyMs']), '$');
      assertEnum(obj.fault, MOCK_FAULTS, '$.fault');
      assertOptional(obj, 'code', (v, p) => assertEnum(v, COMMAND_ERROR_CODES, p), '$');
      assertOptional(obj, 'latencyMs', assertNonNegInt, '$');
      break;
    case 'MOCK_SIMULATE_CAST':
      assertAllowedKeys(obj, new Set(['type', 'owner', 'appName']), '$');
      assertEnum(obj.owner, CAST_OWNERS, '$.owner');
      assertOptional(obj, 'appName', (v, p) => assertEnum(v, WEB_APP_NAMES, p), '$');
      break;
    case 'LOAD_VOD_DETAIL':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'appId', 'itemId']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertEnum(obj.appId, SOURCE_APPS, '$.appId');
      assertString(obj.itemId, '$.itemId');
      break;
    case 'SEND_TEXT':
      assertAllowedKeys(obj, new Set(['type', 'txId', 'text', 'submit']), '$');
      assertNonNegInt(obj.txId, '$.txId');
      assertString(obj.text, '$.text');
      assertOptional(obj, 'submit', assertBoolean, '$');
      break;
    default:
      throw new WireContractError('$.type', `unknown ClientCommand tag "${tag}"`);
  }

  return obj as unknown as ClientCommand;
}

function parseTvOsHostEventWire(raw: string): TvOsHostEvent {
  const obj = assertObject(parseRawJson(raw), '$');
  if (obj.type === 'KEY_INPUT') {
    assertAllowedKeys(obj, new Set(['type', 'key', 'repeat']), '$');
    assertEnum(obj.key, NAVIGATION_KEYS, '$.key');
    assertBoolean(obj.repeat, '$.repeat');
    return obj as unknown as TvOsHostEvent;
  }
  return parseCoreEventWire(raw);
}

const VIEW_STYLE_KEYS = new Set([
  'display',
  'position',
  'flexDirection',
  'justifyContent',
  'alignItems',
  'flexGrow',
  'flexShrink',
  'width',
  'height',
  'top',
  'left',
  'right',
  'bottom',
  'padding',
  'paddingHorizontal',
  'paddingVertical',
  'gap',
  'backgroundColor',
  'borderRadius',
  'borderWidth',
  'borderColor',
  'overflow',
  'opacity',
  'scale',
  'translateX',
  'translateY',
  'transitionMs',
]);

const TEXT_STYLE_KEYS = new Set([
  ...VIEW_STYLE_KEYS,
  'color',
  'fontSize',
  'fontWeight',
  'textAlign',
]);

function parseSceneOpWire(raw: string): SceneOp {
  const parsed = parseRawJson(raw);
  if (!Array.isArray(parsed) || parsed.length < 2) {
    throw new WireContractError('$', 'SceneOp must be a tuple of at least 2 elements');
  }
  const op = assertNonNegInt(parsed[0], '$[0]');
  switch (op) {
    case 1: // CREATE_VIEW
      if (parsed.length !== 3) throw new WireContractError('$', 'CREATE_VIEW requires arity 3');
      assertNonNegInt(parsed[1], '$[1]');
      assertAllowedKeys(assertObject(parsed[2], '$[2]'), VIEW_STYLE_KEYS, '$[2]');
      break;
    case 2: // CREATE_TEXT
      if (parsed.length !== 5) throw new WireContractError('$', 'CREATE_TEXT requires arity 5');
      assertNonNegInt(parsed[1], '$[1]');
      assertString(parsed[2], '$[2]');
      assertAllowedKeys(assertObject(parsed[3], '$[3]'), TEXT_STYLE_KEYS, '$[3]');
      assertNonNegInt(parsed[4], '$[4]');
      break;
    case 3: // CREATE_IMAGE
      if (parsed.length !== 4) throw new WireContractError('$', 'CREATE_IMAGE requires arity 4');
      assertNonNegInt(parsed[1], '$[1]');
      assertString(parsed[2], '$[2]');
      assertAllowedKeys(assertObject(parsed[3], '$[3]'), VIEW_STYLE_KEYS, '$[3]');
      break;
    case 4: // UPDATE_STYLE
      if (parsed.length !== 3) throw new WireContractError('$', 'UPDATE_STYLE requires arity 3');
      assertNonNegInt(parsed[1], '$[1]');
      assertAllowedKeys(assertObject(parsed[2], '$[2]'), TEXT_STYLE_KEYS, '$[2]');
      break;
    case 5: // UPDATE_TEXT
      if (parsed.length !== 3) throw new WireContractError('$', 'UPDATE_TEXT requires arity 3');
      assertNonNegInt(parsed[1], '$[1]');
      assertString(parsed[2], '$[2]');
      break;
    case 6: // UPDATE_IMAGE
      if (parsed.length !== 3) throw new WireContractError('$', 'UPDATE_IMAGE requires arity 3');
      assertNonNegInt(parsed[1], '$[1]');
      assertString(parsed[2], '$[2]');
      break;
    case 7: // APPEND_CHILD
      if (parsed.length !== 3) throw new WireContractError('$', 'APPEND_CHILD requires arity 3');
      assertNonNegInt(parsed[1], '$[1]');
      assertNonNegInt(parsed[2], '$[2]');
      break;
    case 8: // INSERT_BEFORE
      if (parsed.length !== 4) throw new WireContractError('$', 'INSERT_BEFORE requires arity 4');
      assertNonNegInt(parsed[1], '$[1]');
      assertNonNegInt(parsed[2], '$[2]');
      assertNonNegInt(parsed[3], '$[3]');
      break;
    case 9: // REMOVE_CHILD
      if (parsed.length !== 3) throw new WireContractError('$', 'REMOVE_CHILD requires arity 3');
      assertNonNegInt(parsed[1], '$[1]');
      assertNonNegInt(parsed[2], '$[2]');
      break;
    case 10: // DESTROY_NODE
      if (parsed.length !== 2) throw new WireContractError('$', 'DESTROY_NODE requires arity 2');
      assertNonNegInt(parsed[1], '$[1]');
      break;
    default:
      throw new WireContractError('$[0]', `unknown SceneOp opcode ${op}`);
  }
  return parsed as unknown as SceneOp;
}

/**
 * Independent literal golden JSON wire fixtures matching `core/crates/tvos-protocol/tests/protocol_tests.rs`.
 */
const GOLDEN_CORE_EVENTS: ReadonlyArray<{
  tag: CoreEvent['type'];
  raw: string;
  assertParsed: (ev: CoreEvent) => void;
}> = [
  {
    tag: 'WELCOME',
    raw: '{"type":"WELCOME","protocolVersion":1,"player":{"serverTimeMs":1700000000000,"lastAckTxId":4,"mode":"live","channelId":"ch_101","contentId":null,"paused":false,"speed":1,"positionMs":1700000000000,"bufferedAheadMs":4500,"window":{"minSeekMs":1699900000000,"maxSeekMs":1700000000000,"seekable":true},"sourceApp":"sweettv","abrCap":"1080p"},"channels":[{"id":"ch_101","number":1,"title":"СТБ HD","logoUri":"cache://logo/ch_101.webp","archiveHours":168}]}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('WELCOME');
      if (ev.type !== 'WELCOME') return;
      expect(ev.protocolVersion).toBe(1);
      expect(ev.player.channelId).toBe('ch_101');
      expect(ev.player.contentId).toBeNull();
      expect(ev.player.sourceApp).toBe('sweettv');
      expect(ev.player.abrCap).toBe('1080p');
      expect(ev.channels[0].title).toBe('СТБ HD');
      expect(ev.channels[0].archiveHours).toBe(168);
    },
  },
  {
    tag: 'PLAYER_STATE',
    raw: '{"type":"PLAYER_STATE","player":{"serverTimeMs":1000000,"lastAckTxId":0,"mode":"idle","channelId":null,"contentId":null,"paused":false,"speed":1,"positionMs":0,"bufferedAheadMs":0,"window":{"minSeekMs":0,"maxSeekMs":0,"seekable":false},"volume":85,"muted":false,"drmProtected":true}}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('PLAYER_STATE');
      if (ev.type !== 'PLAYER_STATE') return;
      expect(ev.player.mode).toBe('idle');
      expect(ev.player.volume).toBe(85);
      expect(ev.player.drmProtected).toBe(true);
    },
  },
  {
    tag: 'EPG_SLICE',
    raw: '{"type":"EPG_SLICE","channelId":"ch_1","programs":[{"id":"p1","channelId":"ch_1","title":"News","subtitle":"Evening","startMs":1000,"endMs":2000,"canArchive":true}],"requestId":7,"stale":false,"revalidating":false,"fetchedAtMs":1700000000000}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('EPG_SLICE');
      if (ev.type !== 'EPG_SLICE') return;
      expect(ev.channelId).toBe('ch_1');
      expect(ev.requestId).toBe(7);
      expect(ev.programs[0].canArchive).toBe(true);
    },
  },
  {
    tag: 'COMMAND_ERROR',
    raw: '{"type":"COMMAND_ERROR","txId":9,"code":"OUT_OF_WINDOW","message":"Too old"}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('COMMAND_ERROR');
      if (ev.type !== 'COMMAND_ERROR') return;
      expect(ev.txId).toBe(9);
      expect(ev.code).toBe('OUT_OF_WINDOW');
      expect(ev.message).toBe('Too old');
    },
  },
  {
    tag: 'CATALOG_SLICE',
    raw: '{"type":"CATALOG_SLICE","source":"sweettv","section":"movies","folderId":"f1","items":[{"id":"m1","kind":"movie","title":"Film","posterUri":"cache://poster/m1","durationMs":7200000,"year":2025,"imdb":8.2,"favourite":true}],"total":1,"offset":0,"genres":[{"id":"drama","label":"Drama"}],"requestId":11,"filter":"drama","sort":"popular","stale":false,"revalidating":false,"fetchedAtMs":1700000000000}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('CATALOG_SLICE');
      if (ev.type !== 'CATALOG_SLICE') return;
      expect(ev.source).toBe('sweettv');
      expect(ev.items[0].kind).toBe('movie');
      expect(ev.items[0].imdb).toBe(8.2);
      expect(ev.genres?.[0].id).toBe('drama');
    },
  },
  {
    tag: 'QUICK_RESUME_LIST',
    raw: '{"type":"QUICK_RESUME_LIST","capsules":[{"appId":"youtube","section":"subscriptions","filter":"all","focusKey":"v1","scrollIndex":3,"navStack":[{"key":"root","title":"Subscriptions"}],"mediaRef":{"kind":"youtube","id":"v1","positionMs":42000},"updatedAtMs":1700000000000}]}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('QUICK_RESUME_LIST');
      if (ev.type !== 'QUICK_RESUME_LIST') return;
      expect(ev.capsules[0].appId).toBe('youtube');
      expect(ev.capsules[0].mediaRef?.positionMs).toBe(42000);
    },
  },
  {
    tag: 'CAST_STATE',
    raw: '{"type":"CAST_STATE","cast":{"owner":"airplay","deviceName":"iPhone","pinCode":"1234","sinceMs":5000}}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('CAST_STATE');
      if (ev.type !== 'CAST_STATE') return;
      expect(ev.cast.owner).toBe('airplay');
      expect(ev.cast.pinCode).toBe('1234');
    },
  },
  {
    tag: 'ONBOARDING_STATE',
    raw: '{"type":"ONBOARDING_STATE","docs":[{"v":1,"service":"youtube","flow":"signin","state":"active","title":{"tv":"Sign in","phone":"Open link"},"step":0,"steps":[{"id":"s1","tv":"Step 1","phone":"Tap"}],"code":"KQX-7MD-P4W","link":"https://google.com/device","chips":[[{"t":"Code","s":"now"}]],"items":[{"id":"key","label":"API Key","s":"ok"}],"round":1,"rounds":2,"expiresMs":1700000600000}]}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('ONBOARDING_STATE');
      if (ev.type !== 'ONBOARDING_STATE') return;
      expect(ev.docs[0].v).toBe(1);
      expect(ev.docs[0].code).toBe('KQX-7MD-P4W');
      expect(ev.docs[0].chips?.[0][0].s).toBe('now');
    },
  },
  {
    tag: 'SYSTEM_STATE',
    raw: '{"type":"SYSTEM_STATE","system":{"lang":"uk","audioOut":"hdmi","cecState":"on","qualityCap":"unlimited","favourites":["ch_1"],"resumePositions":{"m1":{"positionMs":1200,"durationMs":5000,"updatedAtMs":9999}},"ytKeysConfigured":true,"ytSignedIn":false,"ytHasChannel":"unknown","sweettvSignedIn":true,"deviceIp":"127.0.0.1","networkKind":"ethernet"}}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('SYSTEM_STATE');
      if (ev.type !== 'SYSTEM_STATE') return;
      expect(ev.system.lang).toBe('uk');
      expect(ev.system.resumePositions.m1.positionMs).toBe(1200);
      expect(ev.system.networkKind).toBe('ethernet');
    },
  },
  {
    tag: 'VOD_DETAIL',
    raw: '{"type":"VOD_DETAIL","txId":21,"appId":"sweettv","item":{"id":"epg_503","kind":"show_tv","title":"МастерШеф","description":"Full detail","posterUri":"cache://poster/epg_503","year":2025,"episodeCount":8,"seasons":[{"number":1,"title":"Season 1","episodes":[{"id":"ep1","number":1,"title":"Pilot","durationMs":3600000,"comingSoon":false}]}],"channelId":"ch_stb","startMs":1700000000000},"stale":false,"revalidating":false,"fetchedAtMs":1700000000000}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('VOD_DETAIL');
      if (ev.type !== 'VOD_DETAIL') return;
      expect(ev.txId).toBe(21);
      expect(ev.item.kind).toBe('show_tv');
      expect(ev.item.channelId).toBe('ch_stb');
      expect(ev.item.seasons?.[0].episodes[0].durationMs).toBe(3600000);
    },
  },
  {
    tag: 'TEXT_INPUT',
    raw: '{"type":"TEXT_INPUT","txId":22,"text":"МастерШеф","submit":true}',
    assertParsed: (ev) => {
      expect(ev.type).toBe('TEXT_INPUT');
      if (ev.type !== 'TEXT_INPUT') return;
      expect(ev.txId).toBe(22);
      expect(ev.text).toBe('МастерШеф');
      expect(ev.submit).toBe(true);
    },
  },
];

const GOLDEN_CLIENT_COMMANDS: ReadonlyArray<{
  tag: ClientCommand['type'];
  raw: string;
}> = [
  { tag: 'PLAY_CHANNEL', raw: '{"type":"PLAY_CHANNEL","txId":1,"channelId":"ch_1","startTimestampMs":12345}' },
  { tag: 'SEEK_TO', raw: '{"type":"SEEK_TO","txId":2,"targetMs":55555}' },
  { tag: 'SET_PAUSED', raw: '{"type":"SET_PAUSED","txId":3,"paused":true}' },
  { tag: 'SET_SPEED', raw: '{"type":"SET_SPEED","txId":4,"speed":1.5}' },
  { tag: 'SUBSCRIBE_EPG', raw: '{"type":"SUBSCRIBE_EPG","channelIds":["ch_1"],"fromMs":100,"toMs":200,"requestId":3}' },
  { tag: 'KEY_INPUT', raw: '{"type":"KEY_INPUT","key":"PLAY_PAUSE","repeat":false}' },
  { tag: 'SET_PREVIEW_STREAM', raw: '{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":15}' },
  { tag: 'PLAY_CONTENT', raw: '{"type":"PLAY_CONTENT","txId":5,"source":"youtube","contentId":"abc","startOffsetMs":1000}' },
  { tag: 'STEP_PROGRAM', raw: '{"type":"STEP_PROGRAM","txId":6,"direction":"next"}' },
  { tag: 'STOP_PLAYBACK', raw: '{"type":"STOP_PLAYBACK","txId":7}' },
  { tag: 'SET_VOLUME', raw: '{"type":"SET_VOLUME","txId":8,"volume":80,"muted":false}' },
  { tag: 'TOGGLE_FAVOURITE', raw: '{"type":"TOGGLE_FAVOURITE","txId":9,"favKey":"ch_1"}' },
  {
    tag: 'SAVE_QUICK_RESUME',
    raw: '{"type":"SAVE_QUICK_RESUME","capsule":{"appId":"sweettv","section":"channels","filter":"all","focusKey":"ch_1","scrollIndex":0,"navStack":[],"updatedAtMs":1000}}',
  },
  {
    tag: 'LOAD_CATALOG',
    raw: '{"type":"LOAD_CATALOG","source":"youtube","section":"search","query":"rust","searchKind":"video","offset":0,"limit":20,"requestId":4}',
  },
  { tag: 'CAST_CONTROL', raw: '{"type":"CAST_CONTROL","txId":10,"action":"launch_webapp","appName":"netflix"}' },
  { tag: 'CEC_CONTROL', raw: '{"type":"CEC_CONTROL","txId":11,"action":"wake"}' },
  {
    tag: 'ONBOARDING_ACTION',
    raw: '{"type":"ONBOARDING_ACTION","txId":12,"service":"youtube","flow":"keys","action":"keys_validated","step":3,"checks":{"key":true,"clientId":true,"secret":true}}',
  },
  {
    tag: 'SET_SYSTEM_PREF',
    raw: '{"type":"SET_SYSTEM_PREF","txId":13,"lang":"en","audioOut":"headphones","qualityCap":"720p","activeYtProfileId":"p1"}',
  },
  {
    tag: 'INJECT_MOCK_FAULT',
    raw: '{"type":"INJECT_MOCK_FAULT","fault":"next_command_error","code":"DRM_FAILED","latencyMs":150}',
  },
  { tag: 'MOCK_SIMULATE_CAST', raw: '{"type":"MOCK_SIMULATE_CAST","owner":"miracast"}' },
  { tag: 'LOAD_VOD_DETAIL', raw: '{"type":"LOAD_VOD_DETAIL","txId":14,"appId":"sweettv","itemId":"503"}' },
  { tag: 'SEND_TEXT', raw: '{"type":"SEND_TEXT","txId":15,"text":"search query","submit":true}' },
];

describe('Rust tvos-protocol golden wire contracts', () => {
  it.each(GOLDEN_CORE_EVENTS)(
    'validates golden CoreEvent $tag against strict Rust wire schema',
    ({ tag, raw, assertParsed }) => {
      const ev = parseCoreEventWire(raw);
      expect(ev.type).toBe(tag);
      assertParsed(ev);
    }
  );

  it('covers all 11 CoreEvent discriminant tags', () => {
    expect(new Set(GOLDEN_CORE_EVENTS.map((e) => e.tag)).size).toBe(11);
  });

  it.each(GOLDEN_CLIENT_COMMANDS)(
    'validates golden ClientCommand $tag against strict Rust wire schema',
    ({ tag, raw }) => {
      const cmd = parseClientCommandWire(raw);
      expect(cmd.type).toBe(tag);
    }
  );

  it('covers all 22 ClientCommand discriminant tags', () => {
    expect(new Set(GOLDEN_CLIENT_COMMANDS.map((c) => c.tag)).size).toBe(22);
  });

  it.each<PlaybackSpeed>([1, 1.25, 1.5, 2])(
    'accepts valid numeric PlaybackSpeed %s in SET_SPEED',
    (speed) => {
      const cmd = parseClientCommandWire(`{"type":"SET_SPEED","txId":1,"speed":${speed}}`);
      expect(cmd).toEqual({ type: 'SET_SPEED', txId: 1, speed });
    }
  );

  it.each<NavigationKey>([
    'UP',
    'DOWN',
    'LEFT',
    'RIGHT',
    'OK',
    'BACK',
    'HOME',
    'PLAY_PAUSE',
    'MUTE',
    'MENU',
    'INFO',
    'PREV',
    'NEXT',
  ])('accepts NavigationKey %s in KEY_INPUT and TvOsHostEvent', (key) => {
    const raw = `{"type":"KEY_INPUT","key":"${key}","repeat":false}`;
    expect(parseClientCommandWire(raw)).toEqual({ type: 'KEY_INPUT', key, repeat: false });
    expect(parseTvOsHostEventWire(raw)).toEqual({ type: 'KEY_INPUT', key, repeat: false });
  });

  it('accepts SEND_TEXT with omitted optional submit (Rust #[serde(default)])', () => {
    const cmd = parseClientCommandWire('{"type":"SEND_TEXT","txId":16,"text":"hello"}');
    expect(cmd).toEqual({ type: 'SEND_TEXT', txId: 16, text: 'hello' });
  });

  it('accepts SET_PREVIEW_STREAM with fps 10, 15, or omitted', () => {
    expect(parseClientCommandWire('{"type":"SET_PREVIEW_STREAM","enabled":false}')).toEqual({
      type: 'SET_PREVIEW_STREAM',
      enabled: false,
    });
    expect(parseClientCommandWire('{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":10}')).toEqual({
      type: 'SET_PREVIEW_STREAM',
      enabled: true,
      fps: 10,
    });
  });
});

describe('Hostile & malformed wire payload rejection', () => {
  const INVALID_CLIENT_COMMANDS: ReadonlyArray<{ id: string; raw: string; expectedPath: string }> = [
    { id: 'UTF-8 BOM prefix', raw: '\uFEFF{"type":"STOP_PLAYBACK","txId":1}', expectedPath: '$' },
    { id: 'truncated JSON', raw: '{"type":"SET_SPEED","txId":42', expectedPath: '$' },
    { id: 'JSON array root', raw: '[]', expectedPath: '$' },
    { id: 'JSON null root', raw: 'null', expectedPath: '$' },
    { id: 'missing type discriminant', raw: '{"txId":1}', expectedPath: '$.type' },
    { id: 'unknown command tag', raw: '{"type":"REBOOT_TV","txId":1}', expectedPath: '$.type' },
    { id: 'lowercase tag rejected (must be SCREAMING_SNAKE_CASE)', raw: '{"type":"seek_to","txId":1,"targetMs":0}', expectedPath: '$.type' },
    { id: 'missing txId on SEEK_TO', raw: '{"type":"SEEK_TO","targetMs":500}', expectedPath: '$.txId' },
    { id: 'negative txId rejected', raw: '{"type":"STOP_PLAYBACK","txId":-1}', expectedPath: '$.txId' },
    { id: 'fractional txId rejected', raw: '{"type":"STOP_PLAYBACK","txId":1.5}', expectedPath: '$.txId' },
    { id: 'unknown extra field on SEEK_TO', raw: '{"type":"SEEK_TO","txId":1,"targetMs":0,"extraField":true}', expectedPath: '$.extraField' },
    { id: 'snake_case field name rejected (must be camelCase)', raw: '{"type":"SEEK_TO","tx_id":1,"target_ms":0}', expectedPath: '$.tx_id' },
    { id: 'invalid speed 3', raw: '{"type":"SET_SPEED","txId":42,"speed":3}', expectedPath: '$.speed' },
    { id: 'invalid speed 0', raw: '{"type":"SET_SPEED","txId":42,"speed":0}', expectedPath: '$.speed' },
    { id: 'string speed rejected', raw: '{"type":"SET_SPEED","txId":42,"speed":"1.5"}', expectedPath: '$.speed' },
    { id: 'invalid preview fps 30', raw: '{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":30}', expectedPath: '$.fps' },
    { id: 'unknown NavigationKey', raw: '{"type":"KEY_INPUT","key":"POWER","repeat":false}', expectedPath: '$.key' },
    { id: 'unknown field inside nested checks', raw: '{"type":"ONBOARDING_ACTION","txId":1,"service":"youtube","flow":"keys","action":"keys_validated","checks":{"key":true,"clientId":true,"secret":true,"bogus":1}}', expectedPath: '$.checks.bogus' },
  ];

  it.each(INVALID_CLIENT_COMMANDS)(
    'rejects malformed ClientCommand: $id',
    ({ raw, expectedPath }) => {
      expect(() => parseClientCommandWire(raw)).toThrowError(WireContractError);
      try {
        parseClientCommandWire(raw);
      } catch (err) {
        expect((err as WireContractError).path).toBe(expectedPath);
      }
    }
  );

  const INVALID_CORE_EVENTS: ReadonlyArray<{ id: string; raw: string; expectedPath: string }> = [
    { id: 'UTF-8 BOM prefix', raw: '\uFEFF{"type":"COMMAND_ERROR","txId":1,"code":"DRM_FAILED","message":"x"}', expectedPath: '$' },
    { id: 'unknown CoreEvent tag', raw: '{"type":"PING"}', expectedPath: '$.type' },
    { id: 'WELCOME protocolVersion != 1', raw: '{"type":"WELCOME","protocolVersion":2,"player":{"serverTimeMs":0,"lastAckTxId":0,"mode":"idle","channelId":null,"contentId":null,"paused":false,"speed":1,"positionMs":0,"bufferedAheadMs":0,"window":{"minSeekMs":0,"maxSeekMs":0,"seekable":false}},"channels":[]}', expectedPath: '$.protocolVersion' },
    { id: 'COMMAND_ERROR unknown error code', raw: '{"type":"COMMAND_ERROR","txId":1,"code":"E_UNKNOWN","message":"bad"}', expectedPath: '$.code' },
    { id: 'unknown field on COMMAND_ERROR', raw: '{"type":"COMMAND_ERROR","txId":1,"code":"DRM_FAILED","message":"bad","stack":"trace"}', expectedPath: '$.stack' },
    { id: 'PlayerSnapshot volume > 100', raw: '{"type":"PLAYER_STATE","player":{"serverTimeMs":0,"lastAckTxId":0,"mode":"idle","channelId":null,"contentId":null,"paused":false,"speed":1,"positionMs":0,"bufferedAheadMs":0,"window":{"minSeekMs":0,"maxSeekMs":0,"seekable":false},"volume":101}}', expectedPath: '$.player.volume' },
    { id: 'unknown field inside PlayerSnapshot', raw: '{"type":"PLAYER_STATE","player":{"serverTimeMs":0,"lastAckTxId":0,"mode":"idle","channelId":null,"contentId":null,"paused":false,"speed":1,"positionMs":0,"bufferedAheadMs":0,"window":{"minSeekMs":0,"maxSeekMs":0,"seekable":false},"legacyFlag":true}}', expectedPath: '$.player.legacyFlag' },
    { id: 'VOD_DETAIL invalid VodKind', raw: '{"type":"VOD_DETAIL","txId":1,"appId":"sweettv","item":{"id":"1","kind":"podcast","title":"t","posterUri":"p"}}', expectedPath: '$.item.kind' },
  ];

  it.each(INVALID_CORE_EVENTS)(
    'rejects malformed CoreEvent: $id',
    ({ raw, expectedPath }) => {
      expect(() => parseCoreEventWire(raw)).toThrowError(WireContractError);
      try {
        parseCoreEventWire(raw);
      } catch (err) {
        expect((err as WireContractError).path).toBe(expectedPath);
      }
    }
  );
});

describe('SceneOp tuple wire contracts (opcodes 1..10)', () => {
  const VALID_SCENE_OPS: ReadonlyArray<{ name: string; raw: string; opcode: number }> = [
    { name: 'CREATE_VIEW', raw: '[1,42,{"display":"flex","width":"100%","backgroundColor":236001279,"scale":1.05,"transitionMs":140}]', opcode: 1 },
    { name: 'CREATE_TEXT', raw: '[2,43,"СТБ HD",{"color":4294967295,"fontSize":28,"fontWeight":700,"textAlign":"left"},2]', opcode: 2 },
    { name: 'CREATE_IMAGE', raw: '[3,44,"cache://logo/ch_101.webp",{"width":120,"height":68,"borderRadius":8}]', opcode: 3 },
    { name: 'UPDATE_STYLE', raw: '[4,42,{"opacity":0.5,"translateY":-12}]', opcode: 4 },
    { name: 'UPDATE_TEXT', raw: '[5,43,"1+1 HD"]', opcode: 5 },
    { name: 'UPDATE_IMAGE', raw: '[6,44,"cache://logo/ch_102.webp"]', opcode: 6 },
    { name: 'APPEND_CHILD', raw: '[7,1,42]', opcode: 7 },
    { name: 'INSERT_BEFORE', raw: '[8,1,43,42]', opcode: 8 },
    { name: 'REMOVE_CHILD', raw: '[9,1,43]', opcode: 9 },
    { name: 'DESTROY_NODE', raw: '[10,43]', opcode: 10 },
  ];

  it.each(VALID_SCENE_OPS)('validates SceneOp $name (opcode $opcode)', ({ raw, opcode }) => {
    const op = parseSceneOpWire(raw);
    expect(op[0]).toBe(opcode);
  });

  const INVALID_SCENE_OPS: ReadonlyArray<{ id: string; raw: string }> = [
    { id: 'opcode 0 out of range', raw: '[0,1]' },
    { id: 'opcode 11 out of range', raw: '[11,1]' },
    { id: 'CREATE_TEXT missing maxLines', raw: '[2,1,"hi",{}]' },
    { id: 'DESTROY_NODE extra arg', raw: '[10,1,2]' },
    { id: 'CREATE_VIEW unknown CSS property', raw: '[1,1,{"boxShadow":"0 0 8px black"}]' },
  ];

  it.each(INVALID_SCENE_OPS)('rejects malformed SceneOp: $id', ({ raw }) => {
    expect(() => parseSceneOpWire(raw)).toThrowError(WireContractError);
  });
});
