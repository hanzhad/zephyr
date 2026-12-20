export { TvShellApp, type TvShellAppProps } from './TvShellApp.js';

export {
  appendDigitJump,
  closeTopModalFocus,
  computeGridScrollRow,
  createInitialFocusState,
  DIGIT_JUMP_COMMIT_MS,
  ensureValidGridFocus,
  getActiveModal,
  getSweetTvChipDebounceMs,
  HERO_PREVIEW_DWELL_MS,
  HOME_APP_ITEMS,
  HOME_DRAWER_ITEMS,
  HOME_IDLE_DIM_MS,
  isCinemaSection,
  LOCAL_CHIP_DEBOUNCE_MS,
  moveSpatialFocus,
  openModalFocus,
  REMOTE_CHIP_DEBOUNCE_MS,
  SETTINGS_ROW_MAP,
  stepFocus,
  SWEETTV_SECTIONS,
  YOUTUBE_SECTIONS,
  type ActiveModalType,
  type FocusContext,
  type FocusState,
  type FocusStepOutcome,
  type FocusZone,
  type ModalFocusReturn,
  type ScreenId,
  type SpatialRect,
  type SweetTvSectionId,
  type YouTubeSectionId,
} from './focus-engine.js';

export {
  useTimelineEngine,
  type TimelineEngineApi,
} from './hooks/useTimelineEngine.js';

export {
  useTvShellStore,
  type CatalogCacheEntry,
  type ToastNotice,
  type TvShellStore,
} from './hooks/useTvShellStore.js';

export {
  classifyGuideProgram,
  collapseComingSoonEpisodes,
  filterAndDeduplicateChannels,
  filterProgramsByDay,
  findDefaultGuideCursor,
  getInitials,
  isMovieComingSoon,
  isUhdChannelTitle,
  resolveHeroArtwork,
  resolveNextUpForShell,
  SWEETTV_CHANNEL_TABS,
  type CollapsedEpisodeRow,
  type GuideDayTab,
  type GuideRow,
  type GuideRowStatus,
  type NextUpInfo,
} from './utils/channels.js';

export {
  COLORS,
  LANGUAGE_CATALOG,
  RADII,
  SAFE_CONTENT_HEIGHT,
  SAFE_CONTENT_WIDTH,
  SAFE_MARGIN,
  SAFE_MARGIN_H,
  SAFE_MARGIN_V,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  TYPOGRAPHY,
  resolveLanguageOption,
} from '@tvos/ui-kit';
