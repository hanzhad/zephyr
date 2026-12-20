import type { CoreTransport, LocaleCode } from '@tvos/protocol';
import {
  MockCoreEngine,
  type MockCoreEngineOptions,
} from './mock-core-engine.js';
import {
  WebSocketTransport,
  type WebSocketTransportOptions,
} from './ws-transport.js';

export {
  DEFAULT_DEMO_ANCHOR_MS,
  createDemoChannels,
  createDemoDataset,
  createDemoEpg,
  createDemoOnboardingDoc,
  getCatalogMeta,
  resolveNextUpEpisode,
  type DemoDataset,
  type NextUpResolution,
} from './demo-data.js';

export {
  MockCoreEngine,
  type MockCoreEngineOptions,
  type PreviewCapturer,
  type VirtualPointerState,
} from './mock-core-engine.js';

export {
  WebSocketTransport,
  buildWebSocketUrl,
  type WebSocketConstructor,
  type WebSocketLike,
  type WebSocketTransportOptions,
} from './ws-transport.js';

export interface ParsedTransportOptions {
  host?: string;
  demo: boolean;
  lang?: LocaleCode;
  latencyMs?: number;
}

export interface CreateTransportOptions {
  host?: string;
  demo?: boolean;
  nowMs?: MockCoreEngineOptions['nowMs'];
  latencyMs?: number;
  tickIntervalMs?: number;
  autoStartTimers?: boolean;
  initialLang?: LocaleCode;
  initialChannelId?: string | null;
  protocol?: WebSocketTransportOptions['protocol'];
  path?: string;
  reconnectMinMs?: number;
  reconnectMaxMs?: number;
  WebSocketImpl?: WebSocketTransportOptions['WebSocketImpl'];
  locationProtocol?: string;
}

export function parseTransportOptions(
  search: string,
  defaults?: { defaultHost?: string }
): ParsedTransportOptions {
  const query = search.startsWith('?') ? search.slice(1) : search;
  const params = new URLSearchParams(query);

  const rawHost = params.get('host')?.trim();
  const fallbackHost = defaults?.defaultHost?.trim();
  const host =
    rawHost && rawHost.length > 0
      ? rawHost
      : fallbackHost && fallbackHost.length > 0
        ? fallbackHost
        : undefined;

  const rawDemo = params.get('demo')?.trim().toLowerCase();
  const rawMock = params.get('mock')?.trim().toLowerCase();
  const explicitDemo =
    rawDemo === '1' ||
    rawDemo === 'true' ||
    rawMock === '1' ||
    rawMock === 'true';
  const demo = host ? explicitDemo : true;

  const rawLang = params.get('lang')?.trim().toLowerCase();
  const lang: LocaleCode | undefined =
    rawLang === 'ru' || rawLang === 'uk' || rawLang === 'en'
      ? rawLang
      : undefined;

  const rawLatency = params.get('latencyMs');
  let latencyMs: number | undefined;
  if (rawLatency !== null && rawLatency.trim() !== '') {
    const parsed = Number(rawLatency);
    if (Number.isFinite(parsed) && parsed >= 0) {
      latencyMs = Math.round(parsed);
    }
  }

  return {
    host,
    demo,
    ...(lang ? { lang } : {}),
    ...(latencyMs !== undefined ? { latencyMs } : {}),
  };
}

export function createTransport(
  options: CreateTransportOptions = {}
): CoreTransport {
  const cleanHost = options.host?.trim();
  const useWebSocket = Boolean(cleanHost) && options.demo !== true;

  if (useWebSocket && cleanHost) {
    return new WebSocketTransport({
      host: cleanHost,
      protocol: options.protocol,
      path: options.path,
      reconnectMinMs: options.reconnectMinMs,
      reconnectMaxMs: options.reconnectMaxMs,
      WebSocketImpl: options.WebSocketImpl,
      locationProtocol: options.locationProtocol,
    });
  }

  return new MockCoreEngine({
    nowMs: options.nowMs,
    latencyMs: options.latencyMs,
    tickIntervalMs: options.tickIntervalMs,
    autoStartTimers: options.autoStartTimers,
    initialLang: options.initialLang,
    initialChannelId: options.initialChannelId,
  });
}
