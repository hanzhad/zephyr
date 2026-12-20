import type { NavigationKey } from '@tvos/protocol';

export type ScreenId = 'home' | 'sweettv' | 'youtube' | 'player';

export type SweetTvSectionId =
  | 'search'
  | 'continue'
  | 'favourites'
  | 'shows'
  | 'series'
  | 'movies'
  | 'channels';

export type YouTubeSectionId =
  | 'recommendations'
  | 'subscriptions'
  | 'watch_later'
  | 'history'
  | 'playlists'
  | 'trending'
  | 'search';

export const SWEETTV_SECTIONS: readonly SweetTvSectionId[] = [
  'search',
  'continue',
  'favourites',
  'shows',
  'series',
  'movies',
  'channels',
];

export const YOUTUBE_SECTIONS: readonly YouTubeSectionId[] = [
  'recommendations',
  'subscriptions',
  'watch_later',
  'history',
  'playlists',
  'trending',
  'search',
];

export function isCinemaSection(section: SweetTvSectionId): boolean {
  return section === 'movies' || section === 'series' || section === 'shows';
}

export function getSweetTvGridGeometry(
  section: SweetTvSectionId,
  miniPlayerActive: boolean
): { cols: number; visibleRows: number } {
  if (section === 'channels') {
    return { cols: 1, visibleRows: 7 };
  }
  return { cols: miniPlayerActive ? 4 : 6, visibleRows: 2 };
}

export const SEARCH_MODAL_ROW_MAP: readonly (readonly number[])[] = [
  [0, 1, 2, 3, 4],
  [5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
  [15, 16, 17, 18, 19, 20, 21, 22, 23, 24],
  [25, 26, 27, 28, 29, 30, 31, 32, 33],
  [34],
];

export const SETTINGS_ROW_MAP: readonly (readonly number[])[] = [
  [0], // Row 0: Language selector (28-language vertical scroll)
  [1, 2], // Row 1: Audio output (HDMI, 3.5mm)
  [3, 4, 5], // Row 2: Quality cap (720p, 1080p, Unlimited)
  [6], // Row 3: SWEET.TV account
  [7], // Row 4: YouTube account
  [8], // Row 5: YouTube API Keys
  [9, 10], // Row 6: TV Power CEC (Wake, Standby)
  [11], // Row 7: Phone & Network (scannable QR + LAN URL)
];

export const HOME_DRAWER_ITEMS = [
  'drawer_search',
  'drawer_accounts',
  'drawer_network',
  'drawer_settings',
  'drawer_power',
] as const;

export const HOME_APP_ITEMS = [
  'app_sweettv',
  'app_youtube',
  'app_cast',
  'app_settings',
] as const;

export type FocusZone =
  | 'home_drawer'
  | 'home_resume'
  | 'home_apps'
  | 'sweettv_rail'
  | 'sweettv_header'
  | 'sweettv_chips'
  | 'sweettv_grid'
  | 'sweettv_empty'
  | 'youtube_rail'
  | 'youtube_header'
  | 'youtube_chips'
  | 'youtube_grid'
  | 'youtube_empty'
  | 'player_scrubber'
  | 'player_transport'
  | 'player_speed'
  | 'mini_player'
  | 'modal';

export type ActiveModalType =
  | 'guide'
  | 'movie_detail'
  | 'series_detail'
  | 'settings'
  | 'cec'
  | 'accounts'
  | 'phone_network'
  | 'search_input'
  | 'player_info'
  | 'webapps';

export interface ModalFocusReturn {
  modal: ActiveModalType;
  returnScreen: ScreenId;
  returnZone: FocusZone;
  returnIndex: number;
  returnKey: string;
}

export interface FocusState {
  screen: ScreenId;
  previousScreen: Exclude<ScreenId, 'player'>;
  zone: FocusZone;
  /** Index inside current list/grid/row */
  index: number;
  /** Key of focused item when applicable */
  key: string;
  /** Scroll row offset for 4x2 grids */
  gridScrollRow: number;
  /** Active section in SWEET.TV */
  sweettvSection: SweetTvSectionId;
  sweettvRailIndex: number;
  /** Active section in YouTube */
  youtubeSection: YouTubeSectionId;
  youtubeRailIndex: number;
  /** Active modal stack */
  modalStack: ModalFocusReturn[];
  /** Focused sub-zone inside modal */
  modalZone: 'tabs' | 'actions' | 'list';
  modalIndex: number;
  /** Settings 28-language picker subview state */
  langPickerOpen: boolean;
  langPickerIndex: number;
  /** Pending chip debounce */
  pendingChipId: string | null;
  pendingChipTarget: 'sweettv' | 'youtube' | null;
  /** 0-9 numeric channel jump buffer */
  digitJumpBuffer: string;
  /** Idle dim active on home */
  idleDimmed: boolean;
}

export interface FocusContext {
  homeResumeCount: number;
  sweettvHeaderCount?: number;
  sweettvChipsCount: number;
  sweettvCardsCount: number;
  sweettvHasEmptyCta: boolean;
  youtubeChipsCount: number;
  youtubeCardsCount: number;
  youtubeHasEmptyCta: boolean;
  youtubeInFolder: boolean;
  miniPlayerActive: boolean;
  playerSeekable: boolean;
  playerTransportCount: number;
  playerSpeedCount: number;
  modalTabsCount: number;
  modalActionsCount: number;
  modalListCount: number;
  langCount?: number;
  castBlocking: boolean;
  onboardingActive: boolean;
}

export interface SpatialRect {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export const DIGIT_JUMP_COMMIT_MS = 1500;
export const NAV_SETTLE_DEBOUNCE_MS = 280;
export const LOCAL_CHIP_DEBOUNCE_MS = 120;
export const REMOTE_CHIP_DEBOUNCE_MS = 280;
export const HERO_PREVIEW_DWELL_MS = 1000;
export const HOME_IDLE_DIM_MS = 30_000;

export function getSweetTvChipDebounceMs(section: SweetTvSectionId): number {
  return section === 'channels' || section === 'shows'
    ? LOCAL_CHIP_DEBOUNCE_MS
    : REMOTE_CHIP_DEBOUNCE_MS;
}

export function createInitialFocusState(): FocusState {
  return {
    screen: 'home',
    previousScreen: 'home',
    zone: 'home_apps',
    index: 0,
    key: 'app_sweettv',
    gridScrollRow: 0,
    sweettvSection: 'channels',
    sweettvRailIndex: SWEETTV_SECTIONS.indexOf('channels'),
    youtubeSection: 'recommendations',
    youtubeRailIndex: YOUTUBE_SECTIONS.indexOf('recommendations'),
    modalStack: [],
    modalZone: 'list',
    modalIndex: 0,
    langPickerOpen: false,
    langPickerIndex: 0,
    pendingChipId: null,
    pendingChipTarget: null,
    digitJumpBuffer: '',
    idleDimmed: false,
  };
}

/**
 * Pure 2D spatial LRUD solver for arbitrary layout rectangles.
 */
export function moveSpatialFocus(
  rects: readonly SpatialRect[],
  currentId: string,
  direction: 'UP' | 'DOWN' | 'LEFT' | 'RIGHT'
): string | null {
  const current = rects.find((r) => r.id === currentId);
  if (!current) return rects[0]?.id ?? null;

  const cx = current.x + current.width / 2;
  const cy = current.y + current.height / 2;

  let bestId: string | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const candidate of rects) {
    if (candidate.id === currentId) continue;
    const tx = candidate.x + candidate.width / 2;
    const ty = candidate.y + candidate.height / 2;
    const dx = tx - cx;
    const dy = ty - cy;

    let primary = 0;
    let secondary = 0;

    if (direction === 'LEFT') {
      if (dx >= -1) continue;
      primary = -dx;
      secondary = Math.abs(dy);
    } else if (direction === 'RIGHT') {
      if (dx <= 1) continue;
      primary = dx;
      secondary = Math.abs(dy);
    } else if (direction === 'UP') {
      if (dy >= -1) continue;
      primary = -dy;
      secondary = Math.abs(dx);
    } else {
      if (dy <= 1) continue;
      primary = dy;
      secondary = Math.abs(dx);
    }

    const score = primary + secondary * 2.5;
    if (score < bestScore) {
      bestScore = score;
      bestId = candidate.id;
    }
  }

  return bestId;
}

export function openModalFocus(
  state: FocusState,
  modal: ActiveModalType,
  initialZone: 'tabs' | 'actions' | 'list' = 'list',
  initialIndex = 0
): FocusState {
  const entry: ModalFocusReturn = {
    modal,
    returnScreen: state.screen,
    returnZone: state.zone,
    returnIndex: state.index,
    returnKey: state.key,
  };
  return {
    ...state,
    modalStack: [...state.modalStack, entry],
    modalZone: initialZone,
    modalIndex: Math.max(0, initialIndex),
    langPickerOpen: false,
    langPickerIndex: 0,
    digitJumpBuffer: '',
    idleDimmed: false,
  };
}

export function closeTopModalFocus(state: FocusState): FocusState {
  if (state.modalStack.length === 0) return state;
  const popped = state.modalStack[state.modalStack.length - 1];
  const remaining = state.modalStack.slice(0, -1);
  return {
    ...state,
    screen: popped.returnScreen,
    zone: popped.returnZone,
    index: popped.returnIndex,
    key: popped.returnKey,
    modalStack: remaining,
    modalZone: 'list',
    modalIndex: 0,
    langPickerOpen: false,
  };
}

export function getActiveModal(state: FocusState): ActiveModalType | null {
  if (state.modalStack.length === 0) return null;
  return state.modalStack[state.modalStack.length - 1].modal;
}

export function ensureValidGridFocus(
  state: FocusState,
  cardsCount: number,
  target: 'sweettv' | 'youtube',
  columns = 4,
  visibleRows = 2
): FocusState {
  const gridZone: FocusZone = target === 'sweettv' ? 'sweettv_grid' : 'youtube_grid';
  const emptyZone: FocusZone = target === 'sweettv' ? 'sweettv_empty' : 'youtube_empty';
  const headerZone: FocusZone = target === 'sweettv' ? 'sweettv_header' : 'youtube_header';

  if (state.zone === gridZone && cardsCount === 0) {
    return {
      ...state,
      zone: target === 'sweettv' ? headerZone : emptyZone,
      index: 0,
      gridScrollRow: 0,
    };
  }
  if (state.zone === gridZone) {
    const safeCols = Math.max(1, columns);
    const safeVisibleRows = Math.max(1, visibleRows);
    const clampedIdx = Math.max(0, Math.min(state.index, cardsCount - 1));
    const totalRows = Math.ceil(cardsCount / safeCols);
    const maxScrollRow = Math.max(0, totalRows - safeVisibleRows);
    const rawScroll = computeGridScrollRow(
      clampedIdx,
      state.gridScrollRow,
      safeCols,
      safeVisibleRows
    );
    const nextScroll = Math.min(rawScroll, maxScrollRow);
    if (clampedIdx !== state.index || nextScroll !== state.gridScrollRow) {
      return {
        ...state,
        index: clampedIdx,
        gridScrollRow: nextScroll,
      };
    }
  }
  return state;
}

export function computeGridScrollRow(
  index: number,
  currentScrollRow: number,
  columns = 4,
  visibleRows = 2
): number {
  const row = Math.floor(Math.max(0, index) / columns);
  if (row < currentScrollRow) return row;
  if (row >= currentScrollRow + visibleRows) {
    return row - visibleRows + 1;
  }
  return currentScrollRow;
}

export interface FocusStepOutcome {
  state: FocusState;
  effect?:
    | { type: 'FLUSH_PENDING_CHIP'; target: 'sweettv' | 'youtube'; chipId: string }
    | { type: 'CANCEL_PENDING_CHIP' }
    | { type: 'OPEN_MINI_PLAYER' }
    | { type: 'MINIMIZE_PLAYER' }
    | { type: 'CLOSE_MODAL'; modal: ActiveModalType }
    | { type: 'CANCEL_ONBOARDING' }
    | { type: 'NAVIGATE_HOME' }
    | { type: 'NAVIGATE_BACK_APP' };
}

function clampIdx(idx: number, len: number): number {
  if (len <= 0) return 0;
  if (idx < 0) return 0;
  if (idx >= len) return len - 1;
  return idx;
}

export function stepFocus(
  prev: FocusState,
  key: NavigationKey,
  ctx: FocusContext
): FocusStepOutcome {
  // CJ-2 Wake-only first key: any key press while Home is idle wakes Home
  // without triggering navigation or launching the focused tile.
  if (prev.idleDimmed && prev.screen === 'home') {
    return { state: { ...prev, idleDimmed: false } };
  }
  const state: FocusState = prev.idleDimmed ? { ...prev, idleDimmed: false } : prev;

  // Global HOME always returns cleanly to Home and closes modals
  if (key === 'HOME') {
    return {
      state: {
        ...state,
        screen: 'home',
        previousScreen: 'home',
        zone: 'home_apps',
        index: 0,
        key: HOME_APP_ITEMS[0],
        modalStack: [],
        langPickerOpen: false,
        digitJumpBuffer: '',
        pendingChipId: null,
        pendingChipTarget: null,
      },
      effect: { type: 'NAVIGATE_HOME' },
    };
  }

  // Cast overlay intercepts BACK/OK directly
  if (ctx.castBlocking) {
    return { state };
  }

  // Onboarding overlay: cycle 3 action buttons (0=Next, 1=Renew, 2=Cancel) and cancel on BACK
  if (ctx.onboardingActive) {
    if (key === 'LEFT' || key === 'UP') {
      return {
        state: { ...state, modalIndex: Math.max(0, state.modalIndex - 1) },
      };
    }
    if (key === 'RIGHT' || key === 'DOWN') {
      return {
        state: { ...state, modalIndex: Math.min(2, state.modalIndex + 1) },
      };
    }
    if (key === 'BACK') {
      return {
        state: { ...state, modalIndex: 0 },
        effect: { type: 'CANCEL_ONBOARDING' },
      };
    }
    return { state };
  }

  // MENU toggles rail/main in SWEET.TV & YouTube and closes active modals (Section 9.1)
  if (key === 'MENU') {
    if (state.modalStack.length > 0) {
      const closedModal = state.modalStack[state.modalStack.length - 1].modal;
      const closedState = closeTopModalFocus(state);
      if (closedState.screen === 'sweettv') {
        const railFocus = closedState.zone !== 'sweettv_rail';
        return {
          state: {
            ...closedState,
            zone: railFocus
              ? 'sweettv_rail'
              : ctx.sweettvCardsCount > 0
                ? 'sweettv_grid'
                : 'sweettv_header',
            index: railFocus ? closedState.sweettvRailIndex : 0,
          },
          effect: { type: 'CLOSE_MODAL', modal: closedModal },
        };
      }
      if (closedState.screen === 'youtube') {
        const railFocus = closedState.zone !== 'youtube_rail';
        return {
          state: {
            ...closedState,
            zone: railFocus
              ? 'youtube_rail'
              : ctx.youtubeCardsCount > 0
                ? 'youtube_grid'
                : 'youtube_header',
            index: railFocus ? closedState.youtubeRailIndex : 0,
          },
          effect: { type: 'CLOSE_MODAL', modal: closedModal },
        };
      }
      return { state: closedState, effect: { type: 'CLOSE_MODAL', modal: closedModal } };
    }

    if (state.screen === 'sweettv') {
      if (state.zone === 'sweettv_rail') {
        const targetZone: FocusZone =
          ctx.sweettvCardsCount > 0 ? 'sweettv_grid' : 'sweettv_header';
        return {
          state: {
            ...state,
            zone: targetZone,
            index: 0,
            gridScrollRow: 0,
          },
        };
      }
      return {
        state: {
          ...state,
          zone: 'sweettv_rail',
          index: state.sweettvRailIndex,
        },
      };
    }

    if (state.screen === 'youtube') {
      if (state.zone === 'youtube_rail') {
        const targetZone: FocusZone =
          ctx.youtubeCardsCount > 0 ? 'youtube_grid' : 'youtube_header';
        return {
          state: {
            ...state,
            zone: targetZone,
            index: 0,
            gridScrollRow: 0,
          },
        };
      }
      return {
        state: {
          ...state,
          zone: 'youtube_rail',
          index: state.youtubeRailIndex,
        },
      };
    }
  }

  // Active modal navigation
  if (state.modalStack.length > 0) {
    const activeModal = state.modalStack[state.modalStack.length - 1].modal;
    if (activeModal === 'settings') {
      if (state.langPickerOpen) {
        if (key === 'BACK') {
          return {
            state: {
              ...state,
              langPickerOpen: false,
              modalIndex: 0,
            },
          };
        }
        return stepLanguagePickerFocus(state, key, ctx.langCount ?? 28);
      }
      if (key === 'BACK') {
        return {
          state: closeTopModalFocus(state),
          effect: { type: 'CLOSE_MODAL', modal: activeModal },
        };
      }
      return stepSettingsModalFocus(state, key);
    }
    if (activeModal === 'search_input') {
      if (key === 'BACK') {
        return {
          state: closeTopModalFocus(state),
          effect: { type: 'CLOSE_MODAL', modal: activeModal },
        };
      }
      const r = SEARCH_MODAL_ROW_MAP.findIndex((row) => row.includes(state.modalIndex));
      const rowIdx = r >= 0 ? r : 0;
      const colIdx = Math.max(0, SEARCH_MODAL_ROW_MAP[rowIdx].indexOf(state.modalIndex));
      if (key === 'LEFT' && colIdx > 0) return { state: { ...state, modalIndex: SEARCH_MODAL_ROW_MAP[rowIdx][colIdx - 1] } };
      if (key === 'RIGHT' && colIdx + 1 < SEARCH_MODAL_ROW_MAP[rowIdx].length) return { state: { ...state, modalIndex: SEARCH_MODAL_ROW_MAP[rowIdx][colIdx + 1] } };
      if (key === 'UP' && rowIdx > 0) { const tr = SEARCH_MODAL_ROW_MAP[rowIdx - 1]; return { state: { ...state, modalIndex: tr[Math.min(colIdx, tr.length - 1)] } }; }
      if (key === 'DOWN' && rowIdx + 1 < SEARCH_MODAL_ROW_MAP.length) { const tr = SEARCH_MODAL_ROW_MAP[rowIdx + 1]; return { state: { ...state, modalIndex: tr[Math.min(colIdx, tr.length - 1)] } }; }
      return { state };
    }
    if (key === 'BACK') {
      return {
        state: closeTopModalFocus(state),
        effect: { type: 'CLOSE_MODAL', modal: activeModal },
      };
    }
    return stepModalFocus(state, key, ctx);
  }

  // Player screen navigation
  if (state.screen === 'player') {
    if (key === 'BACK') {
      return {
        state: {
          ...state,
          screen: state.previousScreen,
          zone:
            state.previousScreen === 'sweettv'
              ? ctx.sweettvCardsCount > 0
                ? 'sweettv_grid'
                : 'sweettv_rail'
              : state.previousScreen === 'youtube'
                ? ctx.youtubeCardsCount > 0
                  ? 'youtube_grid'
                  : 'youtube_rail'
                : 'home_apps',
          index: 0,
        },
        effect: { type: 'MINIMIZE_PLAYER' },
      };
    }
    return stepPlayerFocus(state, key, ctx);
  }

  // Mini-player zone navigation (available on Home, SWEET.TV, YouTube)
  if (state.zone === 'mini_player') {
    if (key === 'LEFT' || key === 'RIGHT') {
      return {
        state: { ...state, index: state.index === 0 ? 1 : 0 },
      };
    }
    if (key === 'UP' || key === 'BACK') {
      if (state.screen === 'home') {
        return {
          state: { ...state, zone: 'home_apps', index: HOME_APP_ITEMS.length - 1 },
        };
      }
      if (state.screen === 'sweettv') {
        return {
          state: {
            ...state,
            zone: ctx.sweettvCardsCount > 0 ? 'sweettv_grid' : 'sweettv_header',
            index: 0,
          },
        };
      }
      return {
        state: {
          ...state,
          zone: ctx.youtubeCardsCount > 0 ? 'youtube_grid' : 'youtube_header',
          index: 0,
        },
      };
    }
    return { state };
  }

  if (state.screen === 'home') {
    return stepHomeFocus(state, key, ctx);
  }
  if (state.screen === 'sweettv') {
    return stepSweetTvFocus(state, key, ctx);
  }
  if (state.screen === 'youtube') {
    return stepYouTubeFocus(state, key, ctx);
  }

  return { state };
}

function stepSettingsModalFocus(
  state: FocusState,
  key: NavigationKey
): FocusStepOutcome {
  let rowIdx = 0;
  let colIdx = 0;
  for (let r = 0; r < SETTINGS_ROW_MAP.length; r += 1) {
    const c = SETTINGS_ROW_MAP[r].indexOf(state.modalIndex);
    if (c >= 0) {
      rowIdx = r;
      colIdx = c;
      break;
    }
  }

  if (key === 'LEFT') {
    if (colIdx > 0) {
      return {
        state: { ...state, modalIndex: SETTINGS_ROW_MAP[rowIdx][colIdx - 1] },
      };
    }
    return { state };
  }
  if (key === 'RIGHT') {
    if (colIdx + 1 < SETTINGS_ROW_MAP[rowIdx].length) {
      return {
        state: { ...state, modalIndex: SETTINGS_ROW_MAP[rowIdx][colIdx + 1] },
      };
    }
    return { state };
  }
  if (key === 'UP') {
    if (rowIdx > 0) {
      const targetRow = SETTINGS_ROW_MAP[rowIdx - 1];
      const nextIdx = targetRow[Math.min(colIdx, targetRow.length - 1)];
      return { state: { ...state, modalIndex: nextIdx } };
    }
    return { state };
  }
  if (key === 'DOWN') {
    if (rowIdx + 1 < SETTINGS_ROW_MAP.length) {
      const targetRow = SETTINGS_ROW_MAP[rowIdx + 1];
      const nextIdx = targetRow[Math.min(colIdx, targetRow.length - 1)];
      return { state: { ...state, modalIndex: nextIdx } };
    }
    return { state };
  }
  return { state };
}

function stepLanguagePickerFocus(
  state: FocusState,
  key: NavigationKey,
  total: number
): FocusStepOutcome {
  const safeTotal = Math.max(1, total);
  const idx = clampIdx(state.langPickerIndex, safeTotal);

  // Google TV 2-column SettingsSplitList: right pane is a 1-column vertical list;
  // LEFT returns focus to the left category rail.
  if (key === 'LEFT') {
    return {
      state: {
        ...state,
        langPickerOpen: false,
        modalIndex: 0,
      },
    };
  }
  if (key === 'UP') {
    if (idx > 0) {
      return { state: { ...state, langPickerIndex: idx - 1 } };
    }
    return { state };
  }
  if (key === 'DOWN') {
    if (idx + 1 < safeTotal) {
      return { state: { ...state, langPickerIndex: idx + 1 } };
    }
    return { state };
  }
  return { state };
}

function stepModalFocus(
  state: FocusState,
  key: NavigationKey,
  ctx: FocusContext
): FocusStepOutcome {
  const { modalZone, modalIndex } = state;

  if (modalZone === 'tabs') {
    if (key === 'LEFT') {
      return { state: { ...state, modalIndex: Math.max(0, modalIndex - 1) } };
    }
    if (key === 'RIGHT') {
      return {
        state: {
          ...state,
          modalIndex: clampIdx(modalIndex + 1, ctx.modalTabsCount),
        },
      };
    }
    if (key === 'DOWN') {
      if (ctx.modalActionsCount > 0) {
        return { state: { ...state, modalZone: 'actions', modalIndex: 0 } };
      }
      if (ctx.modalListCount > 0) {
        return { state: { ...state, modalZone: 'list', modalIndex: 0 } };
      }
    }
    return { state };
  }

  if (modalZone === 'actions') {
    if (key === 'LEFT') {
      return { state: { ...state, modalIndex: Math.max(0, modalIndex - 1) } };
    }
    if (key === 'RIGHT') {
      return {
        state: {
          ...state,
          modalIndex: clampIdx(modalIndex + 1, ctx.modalActionsCount),
        },
      };
    }
    if (key === 'UP' && ctx.modalTabsCount > 0) {
      return { state: { ...state, modalZone: 'tabs', modalIndex: 0 } };
    }
    if (key === 'DOWN' && ctx.modalListCount > 0) {
      return { state: { ...state, modalZone: 'list', modalIndex: 0 } };
    }
    return { state };
  }

  // modalZone === 'list'
  if (key === 'UP') {
    if (modalIndex > 0) {
      return { state: { ...state, modalIndex: modalIndex - 1 } };
    }
    if (ctx.modalActionsCount > 0) {
      return { state: { ...state, modalZone: 'actions', modalIndex: 0 } };
    }
    if (ctx.modalTabsCount > 0) {
      return { state: { ...state, modalZone: 'tabs', modalIndex: 0 } };
    }
  }
  if (key === 'DOWN') {
    return {
      state: {
        ...state,
        modalIndex: clampIdx(modalIndex + 1, ctx.modalListCount),
      },
    };
  }
  if (key === 'LEFT') {
    if (modalIndex > 0) {
      return { state: { ...state, modalIndex: modalIndex - 1 } };
    }
  }
  if (key === 'RIGHT') {
    return {
      state: {
        ...state,
        modalIndex: clampIdx(modalIndex + 1, ctx.modalListCount),
      },
    };
  }
  return { state };
}

function stepPlayerFocus(
  state: FocusState,
  key: NavigationKey,
  ctx: FocusContext
): FocusStepOutcome {
  if (state.zone === 'player_scrubber') {
    if (key === 'DOWN') {
      return {
        state: { ...state, zone: 'player_transport', index: Math.min(2, Math.max(0, ctx.playerTransportCount - 1)) },
      };
    }
    return { state };
  }

  if (state.zone === 'player_transport') {
    if (key === 'UP') {
      return {
        state: { ...state, zone: ctx.playerSeekable ? 'player_scrubber' : 'player_transport', index: 0 },
      };
    }
    if (key === 'DOWN') {
      return {
        state: { ...state, zone: 'player_speed', index: 0 },
      };
    }
    if (key === 'LEFT') {
      return { state: { ...state, index: Math.max(0, state.index - 1) } };
    }
    if (key === 'RIGHT') {
      return {
        state: {
          ...state,
          index: clampIdx(state.index + 1, ctx.playerTransportCount),
        },
      };
    }
    return { state };
  }

  // player_speed
  if (key === 'UP') {
    return {
      state: {
        ...state,
        zone: 'player_transport',
        index: Math.min(2, Math.max(0, ctx.playerTransportCount - 1)),
      },
    };
  }
  if (key === 'LEFT') {
    return { state: { ...state, index: Math.max(0, state.index - 1) } };
  }
  if (key === 'RIGHT') {
    return {
      state: {
        ...state,
        index: clampIdx(state.index + 1, ctx.playerSpeedCount),
      },
    };
  }
  return { state };
}

function stepHomeFocus(
  state: FocusState,
  key: NavigationKey,
  ctx: FocusContext
): FocusStepOutcome {
  // Concept A ultra-minimal HomeScreen has no left utility drawer; normalize any legacy drawer focus to home_apps
  if (state.zone === 'home_drawer') {
    return { state: { ...state, zone: 'home_apps', index: 0, key: HOME_APP_ITEMS[0] } };
  }

  if (state.zone === 'home_resume') {
    if (key === 'LEFT') {
      if (state.index > 0) {
        const idx = state.index - 1;
        return { state: { ...state, index: idx, key: `resume_${idx}` } };
      }
      return { state };
    }
    if (key === 'RIGHT') {
      if (state.index + 1 < ctx.homeResumeCount) {
        const idx = state.index + 1;
        return { state: { ...state, index: idx, key: `resume_${idx}` } };
      }
      if (ctx.miniPlayerActive) {
        return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
      }
    }
    if (key === 'DOWN') {
      return { state: { ...state, zone: 'home_apps', index: 0, key: HOME_APP_ITEMS[0] } };
    }
    return { state };
  }

  // home_apps: 4 centered tiles (SWEET.TV, YouTube, AirPlay/Cast, Settings)
  if (key === 'LEFT') {
    if (state.index > 0) {
      const idx = state.index - 1;
      return { state: { ...state, index: idx, key: HOME_APP_ITEMS[idx] } };
    }
    return { state };
  }
  if (key === 'RIGHT') {
    if (state.index + 1 < HOME_APP_ITEMS.length) {
      const idx = state.index + 1;
      return { state: { ...state, index: idx, key: HOME_APP_ITEMS[idx] } };
    }
    if (ctx.miniPlayerActive) {
      return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
    }
  }
  if (key === 'UP' && ctx.homeResumeCount > 0) {
    return { state: { ...state, zone: 'home_resume', index: 0, key: 'resume_0' } };
  }
  if (key === 'DOWN' && ctx.miniPlayerActive) {
    return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
  }
  return { state };
}

function stepSweetTvFocus(
  state: FocusState,
  key: NavigationKey,
  ctx: FocusContext
): FocusStepOutcome {
  if (key === 'BACK') {
    if (state.zone !== 'sweettv_rail') {
      return {
        state: {
          ...state,
          zone: 'sweettv_rail',
          index: state.sweettvRailIndex,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: state.pendingChipId ? { type: 'CANCEL_PENDING_CHIP' } : undefined,
      };
    }
    return {
      state: {
        ...state,
        screen: 'home',
        zone: 'home_apps',
        index: 0,
        key: HOME_APP_ITEMS[0],
        digitJumpBuffer: '',
      },
      effect: { type: 'NAVIGATE_BACK_APP' },
    };
  }

  if (state.zone === 'sweettv_rail') {
    if (key === 'LEFT') {
      const idx = Math.max(0, state.index - 1);
      return {
        state: {
          ...state,
          index: idx,
          sweettvRailIndex: idx,
          sweettvSection: SWEETTV_SECTIONS[idx],
          gridScrollRow: 0,
        },
      };
    }
    if (key === 'RIGHT') {
      const idx = clampIdx(state.index + 1, SWEETTV_SECTIONS.length);
      return {
        state: {
          ...state,
          index: idx,
          sweettvRailIndex: idx,
          sweettvSection: SWEETTV_SECTIONS[idx],
          gridScrollRow: 0,
        },
      };
    }
    if (key === 'DOWN') {
      if (ctx.sweettvChipsCount > 0) {
        return { state: { ...state, zone: 'sweettv_chips', index: 0, gridScrollRow: 0 } };
      }
      if (ctx.sweettvCardsCount > 0) {
        return { state: { ...state, zone: 'sweettv_grid', index: 0, gridScrollRow: 0 } };
      }
      return { state: { ...state, zone: 'sweettv_header', index: 0, gridScrollRow: 0 } };
    }
    return { state };
  }

  if (state.zone === 'sweettv_header') {
    const headerCount = Math.max(1, ctx.sweettvHeaderCount ?? 3);
    if (key === 'UP') {
      return {
        state: { ...state, zone: 'sweettv_rail', index: state.sweettvRailIndex },
      };
    }
    if (key === 'LEFT') {
      if (state.index > 0) {
        return { state: { ...state, index: state.index - 1 } };
      }
      return {
        state: { ...state, zone: 'sweettv_rail', index: state.sweettvRailIndex },
      };
    }
    if (key === 'RIGHT') {
      // Header has search (0), sort (1), fav (2), optional guide (3)
      if (state.index < headerCount - 1) {
        return { state: { ...state, index: state.index + 1 } };
      }
      if (ctx.miniPlayerActive) {
        return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
      }
    }
    if (key === 'DOWN') {
      if (ctx.sweettvChipsCount > 0) {
        return { state: { ...state, zone: 'sweettv_chips', index: 0 } };
      }
      if (ctx.sweettvCardsCount > 0) {
        return { state: { ...state, zone: 'sweettv_grid', index: 0, gridScrollRow: 0 } };
      }
      if (ctx.sweettvHasEmptyCta) {
        return { state: { ...state, zone: 'sweettv_empty', index: 0 } };
      }
    }
    return { state };
  }

  if (state.zone === 'sweettv_chips') {
    if (key === 'LEFT') {
      if (state.index > 0) {
        return { state: { ...state, index: state.index - 1 } };
      }
      const hadPending = Boolean(state.pendingChipId);
      return {
        state: {
          ...state,
          zone: 'sweettv_rail',
          index: state.sweettvRailIndex,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: hadPending ? { type: 'CANCEL_PENDING_CHIP' } : undefined,
      };
    }
    if (key === 'RIGHT') {
      return {
        state: { ...state, index: clampIdx(state.index + 1, ctx.sweettvChipsCount) },
      };
    }
    if (key === 'UP') {
      const hadPending = Boolean(state.pendingChipId);
      return {
        state: {
          ...state,
          zone: 'sweettv_header',
          index: 0,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: hadPending ? { type: 'CANCEL_PENDING_CHIP' } : undefined,
      };
    }
    if (key === 'DOWN') {
      // Section 9.1: Down from chips does nothing when cards.length === 0,
      // unless a chip settle is pending (in which case DOWN commits immediately).
      if (ctx.sweettvCardsCount === 0 && !state.pendingChipId) {
        return { state };
      }
      const pendingChip =
        state.pendingChipTarget === 'sweettv' ? state.pendingChipId : null;
      return {
        state: {
          ...state,
          zone: 'sweettv_grid',
          index: 0,
          gridScrollRow: 0,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: pendingChip
          ? { type: 'FLUSH_PENDING_CHIP', target: 'sweettv', chipId: pendingChip }
          : undefined,
      };
    }
    return { state };
  }

  if (state.zone === 'sweettv_empty') {
    if (key === 'UP') {
      return { state: { ...state, zone: 'sweettv_header', index: 0 } };
    }
    if (key === 'LEFT') {
      return { state: { ...state, zone: 'sweettv_rail', index: state.sweettvRailIndex } };
    }
    return { state };
  }

  // sweettv_grid
  if (ctx.sweettvCardsCount === 0) {
    return {
      state: { ...state, zone: 'sweettv_header', index: 0, gridScrollRow: 0 },
    };
  }
  const { cols, visibleRows } = getSweetTvGridGeometry(
    state.sweettvSection,
    ctx.miniPlayerActive
  );
  const col = state.index % cols;
  if (key === 'LEFT') {
    if (col === 0) {
      return { state: { ...state, zone: 'sweettv_rail', index: state.sweettvRailIndex } };
    }
    const nextIdx = state.index - 1;
    return {
      state: {
        ...state,
        index: nextIdx,
        gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols, visibleRows),
      },
    };
  }
  if (key === 'RIGHT') {
    if (col < cols - 1 && state.index + 1 < ctx.sweettvCardsCount) {
      const nextIdx = state.index + 1;
      return {
        state: {
          ...state,
          index: nextIdx,
          gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols, visibleRows),
        },
      };
    }
    if (ctx.miniPlayerActive) {
      return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
    }
    return { state };
  }
  if (key === 'UP') {
    if (state.index < cols) {
      if (ctx.sweettvChipsCount > 0) {
        return { state: { ...state, zone: 'sweettv_chips', index: 0 } };
      }
      return { state: { ...state, zone: 'sweettv_header', index: 0 } };
    }
    const nextIdx = state.index - cols;
    return {
      state: {
        ...state,
        index: nextIdx,
        gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols, visibleRows),
      },
    };
  }
  if (key === 'DOWN') {
    if (state.index + cols < ctx.sweettvCardsCount) {
      const nextIdx = state.index + cols;
      return {
        state: {
          ...state,
          index: nextIdx,
          gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols, visibleRows),
        },
      };
    }
    const currentRow = Math.floor(state.index / cols);
    const lastRow = Math.floor((ctx.sweettvCardsCount - 1) / cols);
    if (currentRow < lastRow) {
      const nextIdx = ctx.sweettvCardsCount - 1;
      return {
        state: {
          ...state,
          index: nextIdx,
          gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols, visibleRows),
        },
      };
    }
    if (ctx.miniPlayerActive) {
      return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
    }
    return { state };
  }

  return { state };
}

function stepYouTubeFocus(
  state: FocusState,
  key: NavigationKey,
  ctx: FocusContext
): FocusStepOutcome {
  if (key === 'BACK') {
    if (ctx.youtubeInFolder) {
      return { state }; // Handled by store to pop folder navStack
    }
    if (state.zone !== 'youtube_rail') {
      const hadPending = Boolean(state.pendingChipId);
      return {
        state: {
          ...state,
          zone: 'youtube_rail',
          index: state.youtubeRailIndex,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: hadPending ? { type: 'CANCEL_PENDING_CHIP' } : undefined,
      };
    }
    return {
      state: {
        ...state,
        screen: 'home',
        zone: 'home_apps',
        index: 1,
        key: HOME_APP_ITEMS[1],
      },
      effect: { type: 'NAVIGATE_BACK_APP' },
    };
  }

  if (state.zone === 'youtube_rail') {
    if (key === 'LEFT') {
      const idx = Math.max(0, state.index - 1);
      return {
        state: {
          ...state,
          index: idx,
          youtubeRailIndex: idx,
          youtubeSection: YOUTUBE_SECTIONS[idx],
          gridScrollRow: 0,
        },
      };
    }
    if (key === 'RIGHT') {
      const idx = clampIdx(state.index + 1, YOUTUBE_SECTIONS.length);
      return {
        state: {
          ...state,
          index: idx,
          youtubeRailIndex: idx,
          youtubeSection: YOUTUBE_SECTIONS[idx],
          gridScrollRow: 0,
        },
      };
    }
    if (key === 'DOWN') {
      if (ctx.youtubeChipsCount > 0) {
        return { state: { ...state, zone: 'youtube_chips', index: 0, gridScrollRow: 0 } };
      }
      if (ctx.youtubeCardsCount > 0) {
        return { state: { ...state, zone: 'youtube_grid', index: 0, gridScrollRow: 0 } };
      }
      if (ctx.youtubeHasEmptyCta) {
        return { state: { ...state, zone: 'youtube_empty', index: 0, gridScrollRow: 0 } };
      }
      return { state: { ...state, zone: 'youtube_header', index: 0, gridScrollRow: 0 } };
    }
    return { state };
  }

  if (state.zone === 'youtube_header') {
    const headerMax = ctx.youtubeInFolder ? 2 : 1;
    if (key === 'UP') {
      return { state: { ...state, zone: 'youtube_rail', index: state.youtubeRailIndex } };
    }
    if (key === 'LEFT') {
      if (state.index > 0) {
        return { state: { ...state, index: state.index - 1 } };
      }
      return { state: { ...state, zone: 'youtube_rail', index: state.youtubeRailIndex } };
    }
    if (key === 'RIGHT') {
      if (state.index < headerMax) {
        return { state: { ...state, index: state.index + 1 } };
      }
      if (ctx.miniPlayerActive) {
        return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
      }
    }
    if (key === 'DOWN') {
      if (ctx.youtubeChipsCount > 0) {
        return { state: { ...state, zone: 'youtube_chips', index: 0 } };
      }
      if (ctx.youtubeCardsCount > 0) {
        return { state: { ...state, zone: 'youtube_grid', index: 0, gridScrollRow: 0 } };
      }
      if (ctx.youtubeHasEmptyCta) {
        return { state: { ...state, zone: 'youtube_empty', index: 0 } };
      }
    }
    return { state };
  }

  if (state.zone === 'youtube_chips') {
    if (key === 'LEFT') {
      if (state.index > 0) {
        return { state: { ...state, index: state.index - 1 } };
      }
      const hadPending = Boolean(state.pendingChipId);
      return {
        state: {
          ...state,
          zone: 'youtube_rail',
          index: state.youtubeRailIndex,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: hadPending ? { type: 'CANCEL_PENDING_CHIP' } : undefined,
      };
    }
    if (key === 'RIGHT') {
      return { state: { ...state, index: clampIdx(state.index + 1, ctx.youtubeChipsCount) } };
    }
    if (key === 'UP') {
      const hadPending = Boolean(state.pendingChipId);
      return {
        state: {
          ...state,
          zone: 'youtube_header',
          index: 0,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: hadPending ? { type: 'CANCEL_PENDING_CHIP' } : undefined,
      };
    }
    if (key === 'DOWN') {
      if (ctx.youtubeCardsCount === 0 && !state.pendingChipId) {
        return { state };
      }
      const pendingChip =
        state.pendingChipTarget === 'youtube' ? state.pendingChipId : null;
      return {
        state: {
          ...state,
          zone: 'youtube_grid',
          index: 0,
          gridScrollRow: 0,
          pendingChipId: null,
          pendingChipTarget: null,
        },
        effect: pendingChip
          ? { type: 'FLUSH_PENDING_CHIP', target: 'youtube', chipId: pendingChip }
          : undefined,
      };
    }
    return { state };
  }

  if (state.zone === 'youtube_empty') {
    if (key === 'UP') {
      return { state: { ...state, zone: 'youtube_header', index: 0 } };
    }
    if (key === 'LEFT') {
      return { state: { ...state, zone: 'youtube_rail', index: state.youtubeRailIndex } };
    }
    return { state };
  }

  // youtube_grid
  if (ctx.youtubeCardsCount === 0) {
    return {
      state: {
        ...state,
        zone: ctx.youtubeHasEmptyCta ? 'youtube_empty' : 'youtube_header',
        index: 0,
        gridScrollRow: 0,
      },
    };
  }

  const cols = ctx.miniPlayerActive ? 3 : 4;
  const col = state.index % cols;
  if (key === 'LEFT') {
    if (col === 0) {
      return { state: { ...state, zone: 'youtube_rail', index: state.youtubeRailIndex } };
    }
    const nextIdx = state.index - 1;
    return {
      state: {
        ...state,
        index: nextIdx,
        gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols),
      },
    };
  }
  if (key === 'RIGHT') {
    if (col < cols - 1 && state.index + 1 < ctx.youtubeCardsCount) {
      const nextIdx = state.index + 1;
      return {
        state: {
          ...state,
          index: nextIdx,
          gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols),
        },
      };
    }
    if (ctx.miniPlayerActive) {
      return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
    }
    return { state };
  }
  if (key === 'UP') {
    if (state.index < cols) {
      if (ctx.youtubeChipsCount > 0) {
        return { state: { ...state, zone: 'youtube_chips', index: 0 } };
      }
      return { state: { ...state, zone: 'youtube_header', index: 0 } };
    }
    const nextIdx = state.index - cols;
    return {
      state: {
        ...state,
        index: nextIdx,
        gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols),
      },
    };
  }
  if (key === 'DOWN') {
    if (state.index + cols < ctx.youtubeCardsCount) {
      const nextIdx = state.index + cols;
      return {
        state: {
          ...state,
          index: nextIdx,
          gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols),
        },
      };
    }
    const currentRow = Math.floor(state.index / cols);
    const lastRow = Math.floor((ctx.youtubeCardsCount - 1) / cols);
    if (currentRow < lastRow) {
      const nextIdx = ctx.youtubeCardsCount - 1;
      return {
        state: {
          ...state,
          index: nextIdx,
          gridScrollRow: computeGridScrollRow(nextIdx, state.gridScrollRow, cols),
        },
      };
    }
    if (ctx.miniPlayerActive) {
      return { state: { ...state, zone: 'mini_player', index: 0, key: 'mini_expand' } };
    }
    return { state };
  }

  return { state };
}

export function appendDigitJump(state: FocusState, digit: string): FocusState {
  if (!/^[0-9]$/.test(digit)) return state;
  if (state.digitJumpBuffer.length >= 4) {
    return { ...state, digitJumpBuffer: digit };
  }
  return { ...state, digitJumpBuffer: state.digitJumpBuffer + digit };
}
