import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  DEFAULT_LOCALE,
  containsSecretPattern,
  createOptimisticTimelineStore,
  t,
  type AbrCap,
  type AudioOutput,
  type CastStateSnapshot,
  type ChannelSummary,
  type ClientCommand,
  type CoreEvent,
  type CoreTransport,
  type LocaleCode,
  type NavigationKey,
  type OnboardingDoc,
  type OptimisticTimelineError,
  type PlayerSnapshot,
  type PreviewFrame,
  type QuickResumeCapsule,
  type SystemStateSnapshot,
  type TouchDeltaFrame,
  type TransportConnectionState,
  type VodCatalogItem,
} from '@tvos/protocol';
import {
  CSS_COLORS,
  RADII,
  resolveLanguageOption,
  type LanguageOption,
} from '@tvos/ui-kit/tokens';
import { EpgLocalStore } from './epg-store.js';
import { NowPlayingSheet } from './components/NowPlayingSheet.js';
import { RemoteTab } from './components/RemoteTab.js';
import { SettingsTab } from './components/SettingsTab.js';
import { SvgIcon } from './components/SvgIcon.js';
import {
  WatchTab,
  type CatalogSliceState,
  type WatchContextState,
} from './components/WatchTab.js';
import {
  CatalogTabCache,
  PhoneImageCache,
  buildCatalogCacheKey,
  getPhoneCatalogFreshnessMs,
} from './utils.js';
import './styles.css';

export interface PhoneRemoteAppProps {
  transport: CoreTransport;
  initialLocale?: LocaleCode;
  initialTab?: NavTab;
  className?: string;
  baseHttpUrl?: string;
  epgStore?: EpgLocalStore;
  imageCache?: PhoneImageCache;
}

type NavTab = 'watch' | 'remote' | 'settings';

function createInitialPlayer(): PlayerSnapshot {
  return {
    serverTimeMs: 0,
    lastAckTxId: 0,
    mode: 'idle',
    channelId: null,
    contentId: null,
    paused: false,
    speed: 1,
    positionMs: 0,
    bufferedAheadMs: 0,
    window: { minSeekMs: 0, maxSeekMs: 0, seekable: false },
    sourceApp: null,
    programId: null,
    episodeId: null,
    title: null,
    posterUri: null,
    volume: 65,
    muted: false,
    abrCap: '1080p',
    drmProtected: false,
  };
}

function createInitialSystem(lang: LocaleCode): SystemStateSnapshot {
  return {
    lang,
    audioOut: 'hdmi',
    cecState: 'on',
    qualityCap: '1080p',
    favourites: [],
    resumePositions: {},
    ytKeysConfigured: false,
    ytSignedIn: false,
    sweettvSignedIn: false,
    deviceIp: '192.168.2.2',
    networkKind: 'wifi',
  };
}

export const PhoneRemoteApp: React.FC<PhoneRemoteAppProps> = ({
  transport,
  initialLocale = DEFAULT_LOCALE,
  initialTab = 'watch',
  className,
  baseHttpUrl,
  epgStore: providedEpgStore,
  imageCache: providedImageCache,
}) => {
  const epgStoreRef = useRef<EpgLocalStore>(
    providedEpgStore ?? new EpgLocalStore()
  );
  const epgStore = epgStoreRef.current;

  const imageCacheRef = useRef<PhoneImageCache>(
    providedImageCache ?? new PhoneImageCache({ maxEntries: 256 })
  );
  const catalogCacheRef = useRef<CatalogTabCache<CatalogSliceState>>(
    new CatalogTabCache<CatalogSliceState>(64)
  );
  const requestSeqRef = useRef<number>(1);
  const nextRequestId = useCallback(() => {
    const id = requestSeqRef.current;
    requestSeqRef.current += 1;
    return id;
  }, []);
  const activeCatalogReqIdRef = useRef<number>(0);
  const activeDetailTxIdRef = useRef<number>(0);
  const inFlightCatalogReqByIdRef = useRef<
    Map<number, { cacheKey: string; offset: number; background: boolean }>
  >(new Map());
  const prevConnStateRef = useRef<TransportConnectionState>(
    transport.getConnectionState()
  );
  const seenYtSectionsRef = useRef<Set<string>>(
    new Set([
      'recommendations',
      'subscriptions',
      'watch_later',
      'history',
      'playlists',
      'trending',
      'search',
    ])
  );

  const optimisticRef = useRef(
    createOptimisticTimelineStore(createInitialPlayer(), Date.now())
  );

  const [activeTab, setActiveTab] = useState<NavTab>(initialTab);
  const [playerOpen, setPlayerOpen] = useState<boolean>(false);
  const [locale, setLocale] = useState<LocaleCode>(initialLocale);
  const [selectedLanguageId, setSelectedLanguageId] = useState<string>(
    () => resolveLanguageOption(initialLocale).id
  );

  const [connectionState, setConnectionState] =
    useState<TransportConnectionState>(() => transport.getConnectionState());
  const [effectivePlayer, setEffectivePlayer] = useState(() =>
    optimisticRef.current.getEffectiveSnapshot()
  );
  const [channels, setChannels] = useState<ChannelSummary[]>([]);
  const [epgVersion, setEpgVersion] = useState<number>(0);
  const [catalog, setCatalog] = useState<CatalogSliceState | null>(null);
  const [catalogVersion, setCatalogVersion] = useState<number>(0);
  const [vodDetailsById, setVodDetailsById] = useState<
    Record<string, VodCatalogItem>
  >({});
  const [capsules, setCapsules] = useState<QuickResumeCapsule[]>([]);
  const [system, setSystem] = useState<SystemStateSnapshot>(() =>
    createInitialSystem(initialLocale)
  );
  const [cast, setCast] = useState<CastStateSnapshot>({
    owner: 'shell',
    sinceMs: 0,
  });
  const [onboardingDocs, setOnboardingDocs] = useState<OnboardingDoc[]>([]);
  const [errorToast, setErrorToast] = useState<OptimisticTimelineError | null>(
    null
  );

  const [previewEnabled, setPreviewEnabled] = useState<boolean>(false);
  const [previewFrame, setPreviewFrame] = useState<PreviewFrame | null>(null);
  const [watchContext, setWatchContext] = useState<WatchContextState | null>(
    null
  );

  const localeRef = useRef(locale);
  localeRef.current = locale;
  const selectedLanguageIdRef = useRef(selectedLanguageId);
  selectedLanguageIdRef.current = selectedLanguageId;
  const qualityCapRef = useRef(system.qualityCap);
  qualityCapRef.current = system.qualityCap;
  const systemRef = useRef(system);
  systemRef.current = system;
  const baseHttpUrlRef = useRef(baseHttpUrl);
  baseHttpUrlRef.current = baseHttpUrl;
  const watchContextRef = useRef(watchContext);
  watchContextRef.current = watchContext;

  const refreshEffectivePlayer = useCallback(() => {
    setEffectivePlayer(optimisticRef.current.getEffectiveSnapshot());
  }, []);

  // Hydrate EPG store from IndexedDB on boot
  useEffect(() => {
    let active = true;
    void epgStore.hydrateFromIndexedDb().then((loaded) => {
      if (active && loaded) {
        setEpgVersion((v) => v + 1);
      }
    });
    return () => {
      active = false;
    };
  }, [epgStore]);

  // Auto-dismiss error toast
  useEffect(() => {
    if (!errorToast) return;
    const timer = setTimeout(() => setErrorToast(null), 4000);
    return () => clearTimeout(timer);
  }, [errorToast]);

  // Connect & subscribe to CoreTransport events
  useEffect(() => {
    const handleEvent = (event: CoreEvent) => {
      switch (event.type) {
        case 'WELCOME':
          optimisticRef.current = createOptimisticTimelineStore(
            event.player,
            Date.now()
          );
          refreshEffectivePlayer();
          if (event.player.mode === 'idle') {
            setWatchContext(null);
          }
          setChannels(event.channels);
          epgStore.upsertChannels(event.channels);
          imageCacheRef.current.prefetchBatch(
            event.channels.map((ch) => ch.logoUri),
            baseHttpUrlRef.current
          );
          setEpgVersion((v) => v + 1);
          break;

        case 'PLAYER_STATE':
          optimisticRef.current.onPlayerState(event.player, Date.now());
          refreshEffectivePlayer();
          if (event.player.mode === 'idle') {
            setWatchContext(null);
          }
          break;

        case 'EPG_SLICE':
          epgStore.upsertPrograms(event.programs);
          setEpgVersion((v) => v + 1);
          break;

        case 'COMMAND_ERROR': {
          const err: OptimisticTimelineError = {
            txId: event.txId,
            code: event.code,
            message: event.message,
          };
          optimisticRef.current.onCommandError(err);
          refreshEffectivePlayer();
          setErrorToast(err);
          break;
        }

        case 'CATALOG_SLICE': {
          if (event.source === 'youtube') {
            seenYtSectionsRef.current.add(event.section);
          }
          const reqMeta =
            event.requestId !== undefined
              ? inFlightCatalogReqByIdRef.current.get(event.requestId)
              : undefined;
          if (event.requestId !== undefined && !event.revalidating) {
            inFlightCatalogReqByIdRef.current.delete(event.requestId);
          }

          const ctx = watchContextRef.current;
          const hasExplicitKeyFields =
            event.filter !== undefined ||
            event.sort !== undefined ||
            event.query !== undefined;
          const cacheKey = hasExplicitKeyFields
            ? buildCatalogCacheKey({
                appId: event.source,
                section: event.section,
                folderId: event.folderId,
                chipId:
                  event.filter ??
                  (event.source === 'youtube'
                    ? 'all'
                    : event.section === 'channels'
                      ? 'main'
                      : 'all'),
                sortId:
                  event.source === 'sweettv' && event.section !== 'channels'
                    ? (event.sort ?? 'popular')
                    : '',
                query: event.query ?? '',
                locale: localeRef.current,
                qualityCap: qualityCapRef.current,
              })
            : (reqMeta?.cacheKey ??
              buildCatalogCacheKey({
                appId: event.source,
                section: event.section,
                folderId: event.folderId,
                chipId:
                  ctx && ctx.source === event.source && ctx.section === event.section
                    ? ctx.filter
                    : event.source === 'youtube'
                      ? 'all'
                      : event.section === 'channels'
                        ? 'main'
                        : 'all',
                sortId:
                  event.source === 'sweettv' && event.section !== 'channels'
                    ? ctx && ctx.source === event.source && ctx.section === event.section
                      ? ctx.sort
                      : 'popular'
                    : '',
                locale: localeRef.current,
                qualityCap: qualityCapRef.current,
              }));

          const existingForKey = catalogCacheRef.current.get(cacheKey);
          if (
            event.requestId !== undefined &&
            existingForKey?.requestId !== undefined &&
            event.requestId < existingForKey.requestId
          ) {
            break;
          }

          let nextSlice: CatalogSliceState = {
            source: event.source,
            section: event.section,
            folderId: event.folderId,
            filter: event.filter,
            sort: event.sort,
            query: event.query,
            cacheKey,
            locale: localeRef.current,
            qualityCap: qualityCapRef.current,
            items: event.items,
            total: event.total,
            offset: event.offset,
            genres: event.genres,
            sortModes: event.sortModes,
            categories: event.categories,
            fetchedAtMs: event.fetchedAtMs ?? Date.now(),
            stale: event.stale,
            revalidating: event.revalidating,
            requestId: event.requestId ?? existingForKey?.requestId,
          };

          if (event.offset > 0) {
            const existing = existingForKey;
            if (existing) {
              const seen = new Set(existing.items.map((it) => it.id));
              const appended = event.items.filter((it) => !seen.has(it.id));
              nextSlice = {
                ...nextSlice,
                items: [...existing.items, ...appended],
                offset: 0,
              };
            }
          }

          catalogCacheRef.current.set(cacheKey, nextSlice);
          imageCacheRef.current.prefetchBatch(
            nextSlice.items.flatMap((it) => [it.posterUri, it.bannerUri]),
            baseHttpUrlRef.current
          );
          const isStaleForeground =
            event.requestId !== undefined &&
            event.requestId < activeCatalogReqIdRef.current;
          if (!isStaleForeground) {
            setCatalog(nextSlice);
          }
          setCatalogVersion((v) => v + 1);
          break;
        }

        case 'VOD_DETAIL': {
          const isStaleDetail =
            activeDetailTxIdRef.current > 0 &&
            event.txId > 0 &&
            event.txId < activeDetailTxIdRef.current;
          if (!isStaleDetail) {
            setVodDetailsById((prev) => ({
              ...prev,
              [event.item.id]: event.item,
            }));
          }
          catalogCacheRef.current.updateItem(event.appId, event.item);
          imageCacheRef.current.prefetchBatch(
            [event.item.posterUri, event.item.bannerUri],
            baseHttpUrlRef.current
          );
          setCatalog((prev) => {
            if (!prev || prev.source !== event.appId) return prev;
            let changed = false;
            const items = prev.items.map((it) => {
              if (it.id === event.item.id) {
                changed = true;
                return event.item;
              }
              return it;
            });
            return changed ? { ...prev, items } : prev;
          });
          setCatalogVersion((v) => v + 1);
          break;
        }

        case 'QUICK_RESUME_LIST':
          setCapsules(event.capsules);
          imageCacheRef.current.prefetchBatch(
            event.capsules.map((c) => c.snapshotUri),
            baseHttpUrlRef.current
          );
          break;

        case 'CAST_STATE':
          setCast(event.cast);
          if (event.cast.owner !== 'shell') {
            setWatchContext(null);
          }
          break;

        case 'ONBOARDING_STATE':
          setOnboardingDocs(event.docs);
          break;

        case 'SYSTEM_STATE': {
          const prevSys = systemRef.current;
          let cacheInvalidated = false;

          if (
            prevSys.favourites.length !== event.system.favourites.length ||
            prevSys.favourites.some((f, i) => f !== event.system.favourites[i])
          ) {
            catalogCacheRef.current.deleteBySection('sweettv', 'favourites');
            cacheInvalidated = true;
          }

          const prevResumeKeys = Object.keys(prevSys.resumePositions);
          const nextResumeKeys = Object.keys(event.system.resumePositions);
          if (
            prevResumeKeys.length !== nextResumeKeys.length ||
            nextResumeKeys.some(
              (k) =>
                prevSys.resumePositions[k]?.positionMs !==
                event.system.resumePositions[k]?.positionMs
            )
          ) {
            catalogCacheRef.current.deleteBySection('sweettv', 'continue');
            cacheInvalidated = true;
          }

          if (
            (prevSys.activeYtProfileId ?? null) !==
              (event.system.activeYtProfileId ?? null) ||
            prevSys.ytSignedIn !== event.system.ytSignedIn ||
            prevSys.ytKeysConfigured !== event.system.ytKeysConfigured ||
            prevSys.ytHasChannel !== event.system.ytHasChannel
          ) {
            for (const sec of seenYtSectionsRef.current) {
              catalogCacheRef.current.deleteBySection('youtube', sec);
            }
            for (const [reqId, meta] of Array.from(inFlightCatalogReqByIdRef.current.entries())) {
              if (meta.cacheKey.startsWith('["youtube"')) {
                inFlightCatalogReqByIdRef.current.delete(reqId);
              }
            }
            setCatalog((prev) => (prev?.source === 'youtube' ? null : prev));
            cacheInvalidated = true;
          }

          if (cacheInvalidated) {
            setCatalogVersion((v) => v + 1);
          }

          systemRef.current = event.system;
          qualityCapRef.current = event.system.qualityCap;
          setSystem(event.system);
          if (
            event.system.lang &&
            event.system.lang !==
              resolveLanguageOption(selectedLanguageIdRef.current).coreLocale
          ) {
            const resolved = resolveLanguageOption(event.system.lang);
            selectedLanguageIdRef.current = resolved.id;
            setSelectedLanguageId(resolved.id);
            localeRef.current = event.system.lang;
            setLocale(event.system.lang);
          }
          break;
        }
      }
    };

    const unsubEvent = transport.onEvent(handleEvent);
    const unsubPreview = transport.onPreviewFrame((frame) => {
      setPreviewFrame(frame);
    });
    const unsubConn = transport.onConnectionState((st) => {
      const prev = prevConnStateRef.current;
      prevConnStateRef.current = st;
      setConnectionState(st);
      if (prev === 'reconnecting' && st === 'connected') {
        catalogCacheRef.current.markAllStale();
        setCatalogVersion((v) => v + 1);
        const ctx = watchContextRef.current;
        if (ctx && !(ctx.source === 'sweettv' && ctx.section === 'channels')) {
          const requestId = nextRequestId();
          const cacheKey = buildCatalogCacheKey({
            appId: ctx.source,
            section: ctx.section,
            chipId: ctx.filter,
            sortId: ctx.source === 'sweettv' ? ctx.sort : '',
            locale: localeRef.current,
            qualityCap: qualityCapRef.current,
          });
          inFlightCatalogReqByIdRef.current.set(requestId, {
            cacheKey,
            offset: 0,
            background: true,
          });
          transport.sendCommand({
            type: 'LOAD_CATALOG',
            requestId,
            source: ctx.source,
            section: ctx.section,
            filter: ctx.filter,
            sort: ctx.source === 'sweettv' ? ctx.sort : undefined,
            limit: 50,
          });
        }
      }
    });

    setConnectionState(transport.getConnectionState());
    if (transport.getConnectionState() === 'disconnected') {
      void transport.connect();
    }

    return () => {
      unsubEvent();
      unsubPreview();
      unsubConn();
    };
  }, [transport, epgStore, refreshEffectivePlayer]);

  const sendOptimisticCommand = useCallback(
    (
      partial:
        | Omit<Extract<ClientCommand, { type: 'SEEK_TO' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'SET_PAUSED' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'SET_SPEED' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'STEP_PROGRAM' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'STOP_PLAYBACK' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'SET_VOLUME' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'PLAY_CHANNEL' }>, 'txId'>
        | Omit<Extract<ClientCommand, { type: 'PLAY_CONTENT' }>, 'txId'>
    ) => {
      const txId = optimisticRef.current.allocateTxId();
      const cmd = { ...partial, txId } as ClientCommand;
      optimisticRef.current.enqueue(cmd, Date.now());
      refreshEffectivePlayer();
      transport.sendCommand(cmd);
    },
    [transport, refreshEffectivePlayer]
  );

  const sendTxCommand = useCallback(
    (cmdWithoutTx: Record<string, unknown> & { type: ClientCommand['type'] }) => {
      const txId = optimisticRef.current.allocateTxId();
      const cmd = { ...cmdWithoutTx, txId } as unknown as ClientCommand;
      transport.sendCommand(cmd);
    },
    [transport]
  );

  const handleLoadCatalog = useCallback(
    (opts: Omit<Extract<ClientCommand, { type: 'LOAD_CATALOG' }>, 'type'>) => {
      const chipId =
        opts.source === 'youtube'
          ? (opts.filter ?? opts.searchKind ?? 'all')
          : (opts.filter ?? '');
      const cacheKey = buildCatalogCacheKey({
        appId: opts.source,
        section: opts.section,
        folderId: opts.folderId,
        chipId,
        sortId: opts.sort,
        query: opts.query,
        locale,
        qualityCap: system.qualityCap,
      });

      let servedStale = false;
      if ((opts.offset ?? 0) === 0) {
        const cached = catalogCacheRef.current.get(cacheKey);
        if (cached) {
          const { freshMs, swrMs } = getPhoneCatalogFreshnessMs(
            opts.source,
            opts.section
          );
          const age = Math.max(0, Date.now() - (cached.fetchedAtMs ?? 0));
          if (freshMs > 0 && age < freshMs) {
            setCatalog(cached);
            return;
          }
          if (swrMs > 0 && age < swrMs) {
            servedStale = true;
            setCatalog({ ...cached, revalidating: true });
          }
        }
      }

      const requestId = nextRequestId();
      if (!servedStale) {
        activeCatalogReqIdRef.current = requestId;
      }
      inFlightCatalogReqByIdRef.current.set(requestId, {
        cacheKey,
        offset: opts.offset ?? 0,
        background: servedStale,
      });
      transport.sendCommand({ type: 'LOAD_CATALOG', requestId, ...opts });
    },
    [transport, locale, system.qualityCap, nextRequestId]
  );

  const getCachedCatalog = useCallback((cacheKey: string) => {
    return catalogCacheRef.current.get(cacheKey);
  }, []);

  const resolveImageUrl = useCallback(
    (uri: string | undefined | null) =>
      imageCacheRef.current.prefetch(uri, baseHttpUrl),
    [baseHttpUrl]
  );

  const handleLoadVodDetail = useCallback(
    (appId: 'sweettv' | 'youtube', itemId: string) => {
      const txId = optimisticRef.current.allocateTxId();
      activeDetailTxIdRef.current = txId;
      transport.sendCommand({
        type: 'LOAD_VOD_DETAIL',
        txId,
        appId,
        itemId,
      });
    },
    [transport]
  );

  const handleSendText = useCallback(
    (text: string, submit = false) => {
      if (containsSecretPattern(text)) {
        setErrorToast({
          txId: 0,
          code: 'INVALID_COMMAND',
          message: t(locale, 'onboarding.secretBlocked'),
        });
        return;
      }
      sendTxCommand({ type: 'SEND_TEXT', text, submit });
    },
    [locale, sendTxCommand]
  );

  const handleSubscribeEpg = useCallback(
    (channelId: string, fromMs: number, toMs: number) => {
      transport.sendCommand({
        type: 'SUBSCRIBE_EPG',
        requestId: nextRequestId(),
        channelIds: [channelId],
        fromMs,
        toMs,
      });
    },
    [transport, nextRequestId]
  );

  const handleSendKey = useCallback(
    (key: NavigationKey) => {
      if (key === 'HOME') {
        setWatchContext(null);
      }
      transport.sendCommand({ type: 'KEY_INPUT', key, repeat: false });
    },
    [transport]
  );

  const handleSendTouchDelta = useCallback(
    (frame: TouchDeltaFrame) => {
      transport.sendTouchDelta(frame);
    },
    [transport]
  );

  const handleTogglePreview = useCallback(
    (enabled: boolean) => {
      setPreviewEnabled(enabled);
      if (!enabled) {
        setPreviewFrame(null);
      }
      transport.sendCommand({
        type: 'SET_PREVIEW_STREAM',
        enabled,
        fps: 10,
      });
    },
    [transport]
  );

  const player = effectivePlayer.snapshot;

  const channelPrograms = useMemo(() => {
    void epgVersion;
    if (!player.channelId) return [];
    return epgStore.getProgramsForChannel(player.channelId);
  }, [player.channelId, epgStore, epgVersion]);

  const showHeaderStatus =
    player.mode !== 'idle' || connectionState !== 'connected';

  const statusText = useMemo(() => {
    if (connectionState === 'disconnected') {
      return t(locale, 'errors.CONNECTION_LOST' as Parameters<typeof t>[1]);
    }
    if (player.mode === 'idle') {
      return t(locale, 'player.statusIdle');
    }
    const title = player.title ?? t(locale, 'common.appName');
    return player.paused
      ? t(locale, 'player.statusPaused', { title })
      : t(locale, 'player.statusPlaying', { title });
  }, [connectionState, locale, player.mode, player.paused, player.title]);

  const statusDotClass =
    connectionState === 'disconnected'
      ? 'pr-status-dot--red'
      : player.mode === 'idle' || player.paused || connectionState === 'reconnecting'
        ? 'pr-status-dot--amber'
        : 'pr-status-dot--green';

  const castSourceLabel = useMemo(() => {
    if (cast.owner === 'airplay') {
      return cast.pinCode
        ? `${t(locale, 'cast.airplay')} (${t(locale, 'cast.airplayPin', { pin: cast.pinCode })})`
        : t(locale, 'cast.airplay');
    }
    if (cast.owner === 'miracast') return t(locale, 'cast.miracast');
    if (cast.owner === 'webapp') {
      return `${t(locale, 'cast.webapp')}${cast.appName ? ` · ${cast.appName.toUpperCase()}` : ''}`;
    }
    if (cast.owner === 'standby') return t(locale, 'cec.stateStandby');
    return '';
  }, [cast, locale]);

  const rootTokenStyle = useMemo(
    () =>
      ({
        '--pr-bg': CSS_COLORS.canvas,
        '--pr-bg-deep': '#EBEDF8',
        '--pr-card': CSS_COLORS.glassBase,
        '--pr-card-hover': CSS_COLORS.glassElevated,
        '--pr-card-glass': CSS_COLORS.glassBase,
        '--pr-glass-focused': CSS_COLORS.glassFocused,
        '--pr-glass-solid': CSS_COLORS.glassSolid,
        '--pr-glass-specular': CSS_COLORS.glassSpecular,
        '--pr-pill': 'rgba(255, 255, 255, 0.62)',
        '--pr-pill-hover': 'rgba(255, 255, 255, 0.86)',
        '--pr-overlay': 'rgba(249, 249, 255, 0.92)',
        '--pr-modal-backdrop': 'rgba(24, 28, 35, 0.36)',
        '--pr-accent': CSS_COLORS.primary,
        '--pr-accent-soft': 'rgba(0, 90, 179, 0.12)',
        '--pr-accent-surface': '#FFFFFF',
        '--pr-progress': CSS_COLORS.progressFill,
        '--pr-gold': '#9A4100',
        '--pr-gold-soft': 'rgba(154, 65, 0, 0.12)',
        '--pr-red': CSS_COLORS.liveBadge,
        '--pr-red-soft': CSS_COLORS.errorContainer,
        '--pr-green': CSS_COLORS.success,
        '--pr-amber': CSS_COLORS.warning,
        '--pr-text': CSS_COLORS.textPrimary,
        '--pr-muted': CSS_COLORS.textSecondary,
        '--pr-dim': '#717786',
        '--pr-text-dark': CSS_COLORS.textOnPrimary,
        '--pr-border': CSS_COLORS.glassSpecular,
        '--pr-track': CSS_COLORS.progressTrack,
        '--pr-radius-sm': `${RADII.sm}px`,
        '--pr-radius-md': `${RADII.md}px`,
        '--pr-radius-lg': `${RADII.xl}px`,
      }) as React.CSSProperties,
    []
  );

  const isMuted = Boolean(player.muted);

  return (
    <div
      className={`pr-root ${className ?? ''}`}
      style={rootTokenStyle}
      data-testid="phone-remote-app"
    >
      {/* Atmospheric Daylight Sky & Alpine Cinema Wash */}
      <div className="pr-backdrop-wash" aria-hidden="true" />

      {/* iOS Safe-Area Top Mask */}
      <div className="pr-safe-top-mask" aria-hidden="true" />

      {/* Top Bar (<= 14% height): Frosted Living Room / Status pill + >=44px Mute, Keyboard, Power */}
      <header className="pr-header" data-testid="pr-header">
        <div
          className="pr-status-pill"
          data-testid={showHeaderStatus ? 'header-status-pill' : 'header-device-pill'}
          title={statusText}
        >
          <span className={`pr-status-dot ${statusDotClass}`} />
          <span className="pr-status-pill__text">
            {showHeaderStatus ? statusText : 'Living Room · Zephyr'}
          </span>
        </div>

        <div className="pr-header__actions">
          <button
            type="button"
            className={`pr-header__icon-btn ${isMuted ? 'pr-header__icon-btn--active' : ''}`}
            data-testid="header-mute-btn"
            aria-label={isMuted ? t(locale, 'player.unmute') : t(locale, 'player.mute')}
            onClick={() =>
              sendOptimisticCommand({ type: 'SET_VOLUME', muted: !isMuted })
            }
          >
            <SvgIcon name={isMuted ? 'volume-up' : 'mute'} size={19} />
          </button>
          <button
            type="button"
            className="pr-header__icon-btn"
            data-testid="header-keyboard-btn"
            aria-label={t(locale, 'remote.keyKeyboard')}
            onClick={() => setActiveTab('remote')}
          >
            <SvgIcon name="keyboard" size={19} />
          </button>
          <button
            type="button"
            className="pr-header__icon-btn pr-header__icon-btn--power"
            data-testid="header-power-btn"
            aria-label={t(locale, 'cec.standby')}
            onClick={() =>
              sendTxCommand({
                type: 'CEC_CONTROL',
                action: system.cecState === 'standby' ? 'wake' : 'standby',
              })
            }
          >
            <SvgIcon name="power" size={19} />
          </button>
        </div>
      </header>

      {/* Cast Banner when cast.owner !== 'shell' */}
      {cast.owner !== 'shell' && (
        <div className="pr-cast-banner" data-testid="cast-banner">
          <span className="pr-cast-banner__text">
            {t(locale, 'cast.nowOnScreen', { source: castSourceLabel })}
          </span>
          <button
            type="button"
            className="pr-cast-banner__btn"
            data-testid="cast-return-tv-btn"
            onClick={() =>
              sendTxCommand({ type: 'CAST_CONTROL', action: 'return_shell' })
            }
          >
            {t(locale, 'cast.returnToShell')}
          </button>
        </div>
      )}

      {/* Command Error Toast (txId rollback feedback) */}
      {errorToast && (
        <div
          className="pr-error-toast"
          role="alert"
          data-testid="error-toast"
        >
          <span>
            {t(locale, `errors.${errorToast.code}` as Parameters<typeof t>[1])}{' '}
            — {errorToast.message}
          </span>
          <button
            type="button"
            className="pr-error-toast__close"
            aria-label={t(locale, 'common.close')}
            onClick={() => setErrorToast(null)}
          >
            <SvgIcon name="close" size={16} />
          </button>
        </div>
      )}

      {/* Main Scrollable Stage */}
      <main className="pr-main">
        {activeTab === 'watch' && (
          <WatchTab
            locale={locale}
            channels={channels}
            system={system}
            capsules={capsules}
            epgStore={epgStore}
            epgVersion={epgVersion}
            catalog={catalog}
            catalogVersion={catalogVersion}
            getCachedCatalog={getCachedCatalog}
            vodDetailsById={vodDetailsById}
            baseHttpUrl={baseHttpUrl}
            resolveImageUrl={resolveImageUrl}
            onWatchContextChange={setWatchContext}
            onExitToHome={() => handleSendKey('HOME')}
            onLoadCatalog={handleLoadCatalog}
            onLoadVodDetail={handleLoadVodDetail}
            onSendText={handleSendText}
            onSubscribeEpg={handleSubscribeEpg}
            onPlayChannel={(channelId, startTimestampMs) =>
              sendOptimisticCommand({
                type: 'PLAY_CHANNEL',
                channelId,
                startTimestampMs,
              })
            }
            onPlayContent={(source, contentId, episodeId, startOffsetMs) =>
              sendOptimisticCommand({
                type: 'PLAY_CONTENT',
                source,
                contentId,
                episodeId,
                startOffsetMs,
              })
            }
            onToggleFavourite={(favKey) =>
              sendTxCommand({ type: 'TOGGLE_FAVOURITE', favKey })
            }
            onSetActiveYtProfile={(activeYtProfileId) =>
              sendTxCommand({ type: 'SET_SYSTEM_PREF', activeYtProfileId })
            }
            onOpenSettingsOnboarding={() => setActiveTab('settings')}
          />
        )}

        {activeTab === 'remote' && (
          <RemoteTab
            locale={locale}
            player={player}
            channels={channels}
            favourites={system.favourites}
            previewEnabled={previewEnabled}
            previewFrame={previewFrame}
            watchContext={watchContext}
            resolveImageUrl={resolveImageUrl}
            onClearWatchContext={() => setWatchContext(null)}
            onSelectContextFilter={(filterId) => {
              if (!watchContext) return;
              const isDefaultChannelTab =
                watchContext.source === 'sweettv' &&
                watchContext.section === 'channels' &&
                (filterId === 'main' || filterId === 'all');
              if (!isDefaultChannelTab) {
                handleLoadCatalog({
                  source: watchContext.source,
                  section: watchContext.section,
                  filter: filterId,
                  sort:
                    watchContext.source === 'sweettv' &&
                    watchContext.section !== 'channels'
                      ? watchContext.sort
                      : undefined,
                  searchKind:
                    watchContext.source === 'youtube' && filterId !== 'all'
                      ? (filterId as 'video' | 'channel' | 'playlist' | 'live')
                      : undefined,
                  limit: 50,
                });
              }
              setWatchContext({ ...watchContext, filter: filterId });
            }}
            onTogglePreview={handleTogglePreview}
            onSendKey={handleSendKey}
            onSendTouchDelta={handleSendTouchDelta}
            onSendVolume={(opts) =>
              sendOptimisticCommand({ type: 'SET_VOLUME', ...opts })
            }
            onTogglePlayPause={() =>
              sendOptimisticCommand({ type: 'SET_PAUSED', paused: !player.paused })
            }
            onPlayChannel={(channelId) =>
              sendOptimisticCommand({ type: 'PLAY_CHANNEL', channelId })
            }
            onQuickSwitchApp={(appId) => {
              if (appId === 'home') {
                handleSendKey('HOME');
              } else {
                setActiveTab('watch');
              }
            }}
            onSendText={handleSendText}
          />
        )}

        {activeTab === 'settings' && (
          <SettingsTab
            locale={locale}
            selectedLanguageId={selectedLanguageId}
            system={system}
            onboardingDocs={onboardingDocs}
            epgStats={epgStore.getStats()}
            onCecControl={(action) =>
              sendTxCommand({ type: 'CEC_CONTROL', action })
            }
            onSetSystemPref={(prefs: {
              lang?: LocaleCode;
              audioOut?: AudioOutput;
              qualityCap?: AbrCap;
            }) => {
              if (prefs.lang) {
                const resolved = resolveLanguageOption(prefs.lang);
                selectedLanguageIdRef.current = resolved.id;
                setSelectedLanguageId(resolved.id);
                localeRef.current = prefs.lang;
                setLocale(prefs.lang);
              }
              sendTxCommand({ type: 'SET_SYSTEM_PREF', ...prefs });
            }}
            onSelectLanguage={(option: LanguageOption) => {
              selectedLanguageIdRef.current = option.id;
              setSelectedLanguageId(option.id);
              localeRef.current = option.coreLocale;
              setLocale(option.coreLocale);
              sendTxCommand({ type: 'SET_SYSTEM_PREF', lang: option.coreLocale });
            }}
            onOnboardingAction={(cmd) =>
              sendTxCommand({ type: 'ONBOARDING_ACTION', ...cmd })
            }
            onInjectFault={(cmd) =>
              transport.sendCommand({ type: 'INJECT_MOCK_FAULT', ...cmd })
            }
            onClearEpg={() => {
              void epgStore.clear().then(() => setEpgVersion((v) => v + 1));
            }}
          />
        )}
      </main>

      {/* Bottom Dock: Compact Now-Playing Bar + Stacked Tab Bar */}
      <div className="pr-bottom-dock">
        <NowPlayingSheet
          locale={locale}
          player={player}
          receivedAtMs={effectivePlayer.receivedAtMs}
          hasPendingTx={effectivePlayer.hasPendingTx}
          channels={channels}
          channelPrograms={channelPrograms}
          baseHttpUrl={baseHttpUrl}
          isOpen={playerOpen}
          onOpenChange={setPlayerOpen}
          onSendCommand={sendOptimisticCommand}
          onSendKey={handleSendKey}
        />

        <nav className="pr-tabbar" aria-label="Navigation">
          {(
            [
              { id: 'watch', icon: 'tv', key: 'remote.tabWatch' },
              { id: 'remote', icon: 'remote', key: 'remote.tabRemote' },
              { id: 'settings', icon: 'settings', key: 'remote.tabSettings' },
            ] as const
          ).map((tab) => (
            <button
              key={tab.id}
              type="button"
              data-testid={`nav-tab-${tab.id}`}
              className={`pr-tabbar__btn ${
                activeTab === tab.id ? 'pr-tabbar__btn--active' : ''
              }`}
              onClick={() => setActiveTab(tab.id)}
            >
              <span className="pr-tabbar__icon" aria-hidden="true">
                <SvgIcon name={tab.icon} size={20} />
              </span>
              <span className="pr-tabbar__label">{t(locale, tab.key)}</span>
            </button>
          ))}
        </nav>
      </div>
    </div>
  );
};
