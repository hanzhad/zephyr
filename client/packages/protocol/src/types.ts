export type LocaleCode = 'ru' | 'uk' | 'en';
export type PlaybackMode = 'idle' | 'live' | 'archive' | 'vod';
export type PlaybackSpeed = 1 | 1.25 | 1.5 | 2;
export type AbrCap = '720p' | '1080p' | 'unlimited';
export type CastOwner = 'shell' | 'airplay' | 'miracast' | 'webapp' | 'standby';
export type AudioOutput = 'hdmi' | 'headphones';
export type CecPowerState = 'on' | 'standby' | 'unknown';
export type SourceApp = 'sweettv' | 'youtube';

export interface TimelineWindow {
  /** Lower bound of DVR archive (Unix ms); 0 for VOD */
  minSeekMs: number;
  /** Current live edge (Unix ms); durationMs for VOD */
  maxSeekMs: number;
  /** Whether seeking and speed changes are allowed */
  seekable: boolean;
}

export interface PlayerSnapshot {
  serverTimeMs: number;
  lastAckTxId: number;
  mode: PlaybackMode;
  channelId: string | null;
  contentId: string | null;
  paused: boolean;
  speed: number;
  positionMs: number;
  bufferedAheadMs: number;
  window: TimelineWindow;
  // Minimal R1 raw-fact extensions (optional for Spike 1 compatibility)
  sourceApp?: 'sweettv' | 'youtube' | null;
  programId?: string | null;
  episodeId?: string | null;
  title?: string | null;
  posterUri?: string | null;
  volume?: number; // 0..100
  muted?: boolean;
  abrCap?: AbrCap;
  drmProtected?: boolean;
}

export interface ChannelSummary {
  id: string;
  number: number;
  title: string;
  logoUri: string;
  archiveHours: number;
  categories?: string[];
  favourite?: boolean;
}

export interface EpgProgram {
  id: string;
  channelId: string;
  title: string;
  subtitle?: string;
  startMs: number; // Unix ms
  endMs: number; // Unix ms
  posterUri?: string;
  canArchive?: boolean;
}

export interface VodCatalogItem {
  id: string;
  kind:
    | 'movie'
    | 'series'
    | 'show_tv'
    | 'show_vod'
    | 'youtube_video'
    | 'youtube_playlist'
    | 'youtube_channel';
  title: string;
  subtitle?: string;
  description?: string;
  posterUri: string;
  bannerUri?: string;
  durationMs?: number;
  year?: number;
  imdb?: number;
  channelTitle?: string;
  publishedMs?: number;
  viewCount?: number;
  isLive?: boolean;
  episodeCount?: number;
  favourite?: boolean;
  seasons?: Array<{
    number: number;
    title: string;
    episodes: Array<{
      id: string;
      number: number;
      title: string;
      durationMs: number;
      posterUri?: string;
      comingSoon?: boolean;
    }>;
  }>;
  channelId?: string;
  startMs?: number;
}

export interface QuickResumeCapsule {
  appId: 'sweettv' | 'youtube';
  section: string;
  filter: string;
  focusKey: string;
  scrollIndex: number;
  navStack: Array<{ key: string; title: string }>;
  mediaRef?: {
    kind: 'channel' | 'archive' | 'vod' | 'youtube';
    id: string;
    positionMs: number;
  } | null;
  snapshotUri?: string;
  updatedAtMs: number;
}

export interface OnboardingStepDoc {
  id: string;
  tv: string;
  phone: string;
}

export interface OnboardingDoc {
  v: 1;
  service: 'youtube' | 'sweettv';
  flow: 'signin' | 'keys';
  state: 'active' | 'done' | 'failed' | 'cancelled';
  kicker?: { tv: string; phone: string };
  title: { tv: string; phone: string };
  step: number;
  steps: OnboardingStepDoc[];
  code?: string;
  link?: string;
  hint?: { tv: string; phone: string };
  warn?: { tv: string; phone: string };
  chips?: Array<Array<{ t: string; s: 'done' | 'now' | 'todo' }>>;
  items?: Array<{ id: string; label: string; s: 'ok' | 'wait' }>;
  round?: number;
  rounds?: number;
  expiresMs: number;
}

export interface CastStateSnapshot {
  owner: CastOwner;
  deviceName?: string;
  pinCode?: string;
  appName?: 'netflix' | 'disney' | 'prime' | 'max';
  sinceMs: number;
}

export interface SystemStateSnapshot {
  lang: LocaleCode;
  audioOut: AudioOutput;
  cecState: CecPowerState;
  qualityCap: AbrCap;
  favourites: string[];
  resumePositions: Record<
    string,
    { positionMs: number; durationMs: number; updatedAtMs: number }
  >;
  ytKeysConfigured: boolean;
  ytSignedIn: boolean;
  ytProfiles?: Array<{ id: string; name: string; avatarColor?: string }>;
  activeYtProfileId?: string | null;
  ytHasChannel?: 'yes' | 'no' | 'unknown';
  sweettvSignedIn: boolean;
  deviceIp: string;
  networkKind: 'wifi' | 'ethernet';
}

export type CommandErrorCode =
  | 'STREAM_UNAVAILABLE'
  | 'OUT_OF_WINDOW'
  | 'DRM_FAILED'
  | 'INVALID_COMMAND'
  | 'CEC_UNAVAILABLE';

export interface CatalogMetaOption {
  id: string;
  label: string;
}

export type CoreEvent =
  | {
      type: 'WELCOME';
      protocolVersion: 1;
      player: PlayerSnapshot;
      channels: ChannelSummary[];
    }
  | { type: 'PLAYER_STATE'; player: PlayerSnapshot }
  | {
      type: 'EPG_SLICE';
      channelId: string;
      programs: EpgProgram[];
      requestId?: number;
      stale?: boolean;
      revalidating?: boolean;
      fetchedAtMs?: number;
    }
  | {
      type: 'COMMAND_ERROR';
      txId: number;
      code: CommandErrorCode;
      message: string;
    }
  | {
      type: 'CATALOG_SLICE';
      source: 'sweettv' | 'youtube';
      section: string;
      folderId?: string;
      requestId?: number;
      filter?: string;
      sort?: string;
      query?: string;
      stale?: boolean;
      revalidating?: boolean;
      fetchedAtMs?: number;
      items: VodCatalogItem[];
      total: number;
      offset: number;
      genres?: CatalogMetaOption[];
      sortModes?: CatalogMetaOption[];
      categories?: CatalogMetaOption[];
    }
  | { type: 'QUICK_RESUME_LIST'; capsules: QuickResumeCapsule[] }
  | { type: 'CAST_STATE'; cast: CastStateSnapshot }
  | { type: 'ONBOARDING_STATE'; docs: OnboardingDoc[] }
  | { type: 'SYSTEM_STATE'; system: SystemStateSnapshot }
  | {
      type: 'VOD_DETAIL';
      txId: number;
      appId: SourceApp;
      item: VodCatalogItem;
      stale?: boolean;
      revalidating?: boolean;
      fetchedAtMs?: number;
    }
  | {
      type: 'TEXT_INPUT';
      txId: number;
      text: string;
      submit: boolean;
    };

export type NavigationKey =
  | 'UP'
  | 'DOWN'
  | 'LEFT'
  | 'RIGHT'
  | 'OK'
  | 'BACK'
  | 'HOME'
  | 'PLAY_PAUSE'
  | 'MUTE'
  | 'MENU'
  | 'INFO'
  | 'PREV'
  | 'NEXT';

export type ClientCommand =
  | {
      type: 'PLAY_CHANNEL';
      txId: number;
      channelId: string;
      startTimestampMs?: number;
    }
  | { type: 'SEEK_TO'; txId: number; targetMs: number }
  | { type: 'SET_PAUSED'; txId: number; paused: boolean }
  | { type: 'SET_SPEED'; txId: number; speed: PlaybackSpeed }
  | {
      type: 'SUBSCRIBE_EPG';
      requestId?: number;
      channelIds: string[];
      fromMs: number;
      toMs: number;
    }
  | { type: 'KEY_INPUT'; key: NavigationKey; repeat: boolean }
  | { type: 'SET_PREVIEW_STREAM'; enabled: boolean; fps?: 10 | 15 }
  // Minimal R1 extensions
  | {
      type: 'PLAY_CONTENT';
      txId: number;
      source: 'vod' | 'youtube';
      contentId: string;
      episodeId?: string;
      startOffsetMs?: number;
    }
  | { type: 'STEP_PROGRAM'; txId: number; direction: 'prev' | 'next' }
  | { type: 'STOP_PLAYBACK'; txId: number }
  | {
      type: 'SET_VOLUME';
      txId: number;
      volume?: number;
      delta?: number;
      muted?: boolean;
    }
  | { type: 'TOGGLE_FAVOURITE'; txId: number; favKey: string }
  | { type: 'SAVE_QUICK_RESUME'; capsule: QuickResumeCapsule }
  | {
      type: 'LOAD_CATALOG';
      requestId?: number;
      source: 'sweettv' | 'youtube';
      section: string;
      folderId?: string;
      filter?: string;
      sort?: string;
      query?: string;
      searchKind?: 'video' | 'channel' | 'playlist' | 'live';
      offset?: number;
      limit?: number;
    }
  | {
      type: 'CAST_CONTROL';
      txId: number;
      action: 'launch_webapp' | 'return_shell' | 'stop_cast';
      appName?: 'netflix' | 'disney' | 'prime' | 'max';
    }
  | { type: 'CEC_CONTROL'; txId: number; action: 'standby' | 'wake' }
  | {
      type: 'ONBOARDING_ACTION';
      txId: number;
      service: 'youtube' | 'sweettv';
      flow: 'signin' | 'keys';
      action:
        | 'start'
        | 'cancel'
        | 'renew'
        | 'step_next'
        | 'tick_toggle'
        | 'keys_validated'
        | 'sign_out';
      step?: number;
      tickId?: string;
      checks?: { key: boolean; clientId: boolean; secret: boolean };
      credentials?: { apiKey: string; clientId: string; clientSecret: string };
    }
  | {
      type: 'SET_SYSTEM_PREF';
      txId: number;
      lang?: LocaleCode;
      audioOut?: AudioOutput;
      qualityCap?: AbrCap;
      activeYtProfileId?: string;
    }
  | {
      type: 'INJECT_MOCK_FAULT';
      fault: 'next_command_error' | 'latency_ms' | 'clear';
      code?: CommandErrorCode;
      latencyMs?: number;
    }
  | {
      type: 'MOCK_SIMULATE_CAST';
      owner: CastOwner;
      appName?: 'netflix' | 'disney' | 'prime' | 'max';
    }
  | {
      type: 'LOAD_VOD_DETAIL';
      txId: number;
      appId: SourceApp;
      itemId: string;
    }
  | {
      type: 'SEND_TEXT';
      txId: number;
      text: string;
      submit?: boolean;
    };

export type TransportConnectionState =
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'disconnected';

export interface TouchDeltaFrame {
  tap: boolean;
  phaseEnd: boolean;
  rightClick: boolean;
  scroll: boolean;
  dx: number; // i16
  dy: number; // i16
}

export interface PreviewFrame {
  drmMasked: boolean;
  timestampMs: number;
  jpeg: Uint8Array;
}

export interface CoreTransport {
  connect(): Promise<void> | void;
  disconnect(): void;
  sendCommand(cmd: ClientCommand): void;
  sendTouchDelta(frame: TouchDeltaFrame): void;
  onEvent(cb: (event: CoreEvent) => void): () => void;
  onPreviewFrame(cb: (frame: PreviewFrame) => void): () => void;
  onConnectionState(
    cb: (state: TransportConnectionState) => void
  ): () => void;
  getConnectionState(): TransportConnectionState;
}

export interface ViewStyle {
  display?: 'flex' | 'none';
  position?: 'relative' | 'absolute';
  flexDirection?: 'row' | 'column';
  justifyContent?: 'flex-start' | 'center' | 'flex-end' | 'space-between';
  alignItems?: 'flex-start' | 'center' | 'flex-end' | 'stretch';
  flexGrow?: number;
  flexShrink?: number;
  width?: number | `${number}%`;
  height?: number | `${number}%`;
  top?: number;
  left?: number;
  right?: number;
  bottom?: number;
  padding?: number;
  paddingHorizontal?: number;
  paddingVertical?: number;
  gap?: number;
  backgroundColor?: number; // 0xRRGGBBAA
  borderRadius?: number;
  borderWidth?: number;
  borderColor?: number; // 0xRRGGBBAA
  overflow?: 'visible' | 'hidden';
  opacity?: number;
  scale?: number;
  translateX?: number;
  translateY?: number;
  transitionMs?: number;
}

export interface TextStyle extends ViewStyle {
  color?: number; // 0xRRGGBBAA
  fontSize?: number;
  fontWeight?: 400 | 600 | 700;
  textAlign?: 'left' | 'center' | 'right';
}

export type SceneOp =
  | [op: 1 /* CREATE_VIEW */, id: number, style: ViewStyle]
  | [
      op: 2 /* CREATE_TEXT */,
      id: number,
      text: string,
      style: TextStyle,
      maxLines: number
    ]
  | [op: 3 /* CREATE_IMAGE */, id: number, src: string, style: ViewStyle]
  | [op: 4 /* UPDATE_STYLE */, id: number, stylePatch: Partial<TextStyle>]
  | [op: 5 /* UPDATE_TEXT */, id: number, text: string]
  | [op: 6 /* UPDATE_IMAGE */, id: number, src: string]
  | [op: 7 /* APPEND_CHILD */, parentId: number, childId: number]
  | [
      op: 8 /* INSERT_BEFORE */,
      parentId: number,
      childId: number,
      beforeId: number
    ]
  | [op: 9 /* REMOVE_CHILD */, parentId: number, childId: number]
  | [op: 10 /* DESTROY_NODE */, id: number];

export type TvOsHostEvent =
  | CoreEvent
  | { type: 'KEY_INPUT'; key: NavigationKey; repeat: boolean };

export interface TvOsHostBridge {
  flushOps(ops: SceneOp[]): void;
  sendCommand(cmd: ClientCommand): void;
  onEvent(cb: (event: TvOsHostEvent) => void): void | (() => void);
  prefetchImage?: (src: string) => void;
}
