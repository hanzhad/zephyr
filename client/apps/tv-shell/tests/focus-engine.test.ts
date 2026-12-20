import { describe, expect, it } from 'vitest';
import {
  appendDigitJump,
  computeGridScrollRow,
  createInitialFocusState,
  DIGIT_JUMP_COMMIT_MS,
  ensureValidGridFocus,
  getActiveModal,
  getSweetTvChipDebounceMs,
  isCinemaSection,
  LOCAL_CHIP_DEBOUNCE_MS,
  moveSpatialFocus,
  openModalFocus,
  REMOTE_CHIP_DEBOUNCE_MS,
  SETTINGS_ROW_MAP,
  stepFocus,
  type FocusContext,
  type FocusState,
  type SpatialRect,
} from '../src/focus-engine.js';

function makeCtx(overrides: Partial<FocusContext> = {}): FocusContext {
  return {
    homeResumeCount: 2,
    sweettvChipsCount: 9,
    sweettvCardsCount: 12,
    sweettvHasEmptyCta: true,
    youtubeChipsCount: 5,
    youtubeCardsCount: 8,
    youtubeHasEmptyCta: true,
    youtubeInFolder: false,
    miniPlayerActive: false,
    playerSeekable: true,
    playerTransportCount: 7,
    playerSpeedCount: 6,
    modalTabsCount: 3,
    modalActionsCount: 2,
    modalListCount: 6,
    castBlocking: false,
    onboardingActive: false,
    ...overrides,
  };
}

describe('focus-engine', () => {
  it('performs 2D spatial LRUD transitions accurately', () => {
    const rects: SpatialRect[] = [
      { id: 'a', x: 100, y: 100, width: 200, height: 100 },
      { id: 'b', x: 350, y: 100, width: 200, height: 100 },
      { id: 'c', x: 100, y: 260, width: 200, height: 100 },
      { id: 'd', x: 350, y: 260, width: 200, height: 100 },
    ];

    expect(moveSpatialFocus(rects, 'a', 'RIGHT')).toBe('b');
    expect(moveSpatialFocus(rects, 'b', 'DOWN')).toBe('d');
    expect(moveSpatialFocus(rects, 'd', 'LEFT')).toBe('c');
    expect(moveSpatialFocus(rects, 'c', 'UP')).toBe('a');
    expect(moveSpatialFocus(rects, 'a', 'LEFT')).toBeNull();
  });

  it('toggles focus between left rail and main grid on MENU and closes active modal', () => {
    const ctx = makeCtx();
    let state: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_grid',
      index: 3,
      sweettvSection: 'channels',
      sweettvRailIndex: 6,
    };

    // Open modal first
    state = openModalFocus(state, 'guide', 'list', 2);
    expect(getActiveModal(state)).toBe('guide');

    // MENU closes modal and focuses rail
    const afterMenu1 = stepFocus(state, 'MENU', ctx);
    expect(getActiveModal(afterMenu1.state)).toBeNull();
    expect(afterMenu1.state.zone).toBe('sweettv_rail');
    expect(afterMenu1.state.index).toBe(6);

    // Second MENU returns focus to grid
    const afterMenu2 = stepFocus(afterMenu1.state, 'MENU', ctx);
    expect(afterMenu2.state.zone).toBe('sweettv_grid');

    // Works identically in YouTube
    const ytStart: FocusState = {
      ...createInitialFocusState(),
      screen: 'youtube',
      zone: 'youtube_rail',
      index: 2,
      youtubeSection: 'watch_later',
      youtubeRailIndex: 2,
    };
    const ytToGrid = stepFocus(ytStart, 'MENU', ctx);
    expect(ytToGrid.state.zone).toBe('youtube_grid');
    const ytToRail = stepFocus(ytToGrid.state, 'MENU', ctx);
    expect(ytToRail.state.zone).toBe('youtube_rail');
    expect(ytToRail.state.index).toBe(2);
  });

  it('prevents focus trap on empty grid (Down from chips does nothing when cards === 0)', () => {
    const emptyCtx = makeCtx({ sweettvCardsCount: 0, youtubeCardsCount: 0 });

    const chipState: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_chips',
      index: 2,
    };
    const afterDown = stepFocus(chipState, 'DOWN', emptyCtx);
    expect(afterDown.state.zone).toBe('sweettv_chips');
    expect(afterDown.state.index).toBe(2);

    const ytChipState: FocusState = {
      ...createInitialFocusState(),
      screen: 'youtube',
      zone: 'youtube_chips',
      index: 1,
    };
    const ytAfterDown = stepFocus(ytChipState, 'DOWN', emptyCtx);
    expect(ytAfterDown.state.zone).toBe('youtube_chips');

    // If grid becomes empty while focused, fallback moves focus out of grid
    const trappedGrid: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_grid',
      index: 5,
    };
    const rescued = ensureValidGridFocus(trappedGrid, 0, 'sweettv');
    expect(rescued.zone).toBe('sweettv_header');
    expect(rescued.index).toBe(0);
  });

  it('buffers 0-9 digit jumps cleanly and preserves 1.5s commit constant', () => {
    expect(DIGIT_JUMP_COMMIT_MS).toBe(1500);
    let state = createInitialFocusState();
    state = appendDigitJump(state, '1');
    state = appendDigitJump(state, '2');
    state = appendDigitJump(state, '5');
    expect(state.digitJumpBuffer).toBe('125');

    // Ignores non-digit and wraps after 4 digits
    state = appendDigitJump(state, 'a');
    expect(state.digitJumpBuffer).toBe('125');
    state = appendDigitJump(state, '9');
    expect(state.digitJumpBuffer).toBe('1259');
    state = appendDigitJump(state, '4');
    expect(state.digitJumpBuffer).toBe('4');
  });

  it('restores exact focus zone and index when closing a modal with BACK', () => {
    const base: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_grid',
      index: 5,
      key: 'vod_dune2',
    };

    const withModal = openModalFocus(base, 'movie_detail', 'actions', 1);
    expect(getActiveModal(withModal)).toBe('movie_detail');

    const movieCtx = makeCtx({ modalActionsCount: 4 });
    const movedInside = stepFocus(withModal, 'RIGHT', movieCtx);
    expect(movedInside.state.modalIndex).toBe(2);

    const closed = stepFocus(movedInside.state, 'BACK', movieCtx);
    expect(getActiveModal(closed.state)).toBeNull();
    expect(closed.state.screen).toBe('sweettv');
    expect(closed.state.zone).toBe('sweettv_grid');
    expect(closed.state.index).toBe(5);
    expect(closed.state.key).toBe('vod_dune2');
  });

  it('enforces chip debounce delays and flushes on Down / cancels on Up or Left', () => {
    expect(getSweetTvChipDebounceMs('channels')).toBe(LOCAL_CHIP_DEBOUNCE_MS);
    expect(getSweetTvChipDebounceMs('shows')).toBe(LOCAL_CHIP_DEBOUNCE_MS);
    expect(getSweetTvChipDebounceMs('movies')).toBe(REMOTE_CHIP_DEBOUNCE_MS);
    expect(getSweetTvChipDebounceMs('series')).toBe(REMOTE_CHIP_DEBOUNCE_MS);

    const pendingState: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_chips',
      index: 1,
      pendingChipId: 'g:sport',
      pendingChipTarget: 'sweettv',
    };

    const flushed = stepFocus(pendingState, 'DOWN', makeCtx());
    expect(flushed.state.zone).toBe('sweettv_grid');
    expect(flushed.effect).toEqual({
      type: 'FLUSH_PENDING_CHIP',
      target: 'sweettv',
      chipId: 'g:sport',
    });

    const cancelledUp = stepFocus(pendingState, 'UP', makeCtx());
    expect(cancelledUp.state.zone).toBe('sweettv_header');
    expect(cancelledUp.effect).toEqual({ type: 'CANCEL_PENDING_CHIP' });

    const cancelledLeft = stepFocus(
      { ...pendingState, index: 0 },
      'LEFT',
      makeCtx()
    );
    expect(cancelledLeft.state.zone).toBe('sweettv_rail');
    expect(cancelledLeft.effect).toEqual({ type: 'CANCEL_PENDING_CHIP' });
  });

  it('preserves scroll row on grid navigation and pagination append', () => {
    expect(computeGridScrollRow(0, 0)).toBe(0);
    expect(computeGridScrollRow(7, 0)).toBe(0);
    expect(computeGridScrollRow(8, 0)).toBe(1);
    expect(computeGridScrollRow(11, 1)).toBe(1);
    expect(computeGridScrollRow(3, 1)).toBe(0);
  });

  it('navigates Settings 0..11 row/col map and Language Picker 2-col LRUD with BACK closing picker only', () => {
    expect(SETTINGS_ROW_MAP).toEqual([
      [0],
      [1, 2],
      [3, 4, 5],
      [6],
      [7],
      [8],
      [9, 10],
      [11],
    ]);

    const ctx = makeCtx({ langCount: 28, modalListCount: 12 });
    let s = openModalFocus(createInitialFocusState(), 'settings', 'list', 0);
    expect(s.modalIndex).toBe(0);

    // Row 0 -> Row 1 (1) -> RIGHT (2) -> DOWN to Row 2 (clamped col 1 => 4) -> RIGHT (5)
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(1);
    s = stepFocus(s, 'RIGHT', ctx).state;
    expect(s.modalIndex).toBe(2);
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(4);
    s = stepFocus(s, 'RIGHT', ctx).state;
    expect(s.modalIndex).toBe(5);

    // DOWN through StatusRowCards 6 -> 7 -> 8 -> Row 6 (9) -> RIGHT (10) -> DOWN (11)
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(6);
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(7);
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(8);
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(9);
    s = stepFocus(s, 'RIGHT', ctx).state;
    expect(s.modalIndex).toBe(10);
    s = stepFocus(s, 'DOWN', ctx).state;
    expect(s.modalIndex).toBe(11);

    // Language Picker subview (1-col vertical SettingsSplitList; LEFT returns to rail)
    let pickerState: FocusState = {
      ...s,
      modalIndex: 0,
      langPickerOpen: true,
      langPickerIndex: 0,
    };
    pickerState = stepFocus(pickerState, 'DOWN', ctx).state;
    expect(pickerState.langPickerIndex).toBe(1);
    pickerState = stepFocus(pickerState, 'DOWN', ctx).state;
    expect(pickerState.langPickerIndex).toBe(2);
    pickerState = stepFocus(pickerState, 'UP', ctx).state;
    expect(pickerState.langPickerIndex).toBe(1);

    // LEFT returns focus from language list to left rail (closes picker only)
    const afterLeft = stepFocus(pickerState, 'LEFT', ctx).state;
    expect(afterLeft.langPickerOpen).toBe(false);
    expect(getActiveModal(afterLeft)).toBe('settings');
    expect(afterLeft.modalIndex).toBe(0);

    // BACK closes only picker, keeping settings open on index 0
    const afterBack = stepFocus(pickerState, 'BACK', ctx).state;
    expect(afterBack.langPickerOpen).toBe(false);
    expect(getActiveModal(afterBack)).toBe('settings');
    expect(afterBack.modalIndex).toBe(0);

    // Next BACK closes settings modal
    const afterModalBack = stepFocus(afterBack, 'BACK', ctx).state;
    expect(getActiveModal(afterModalBack)).toBeNull();
  });

  it('aligns TvArchive (3/2 cols, 2 rows), VodCinema (4/3 cols, 1 row), header index 3, and player_speed index 6', () => {
    expect(isCinemaSection('movies')).toBe(true);
    expect(isCinemaSection('series')).toBe(true);
    expect(isCinemaSection('shows')).toBe(true);
    expect(isCinemaSection('channels')).toBe(false);

    // TvArchiveTemplate channels with miniPlayerActive: cols = 2 -> RIGHT x2 reaches mini_player[0]
    // TvArchiveTemplate split EPG (channels): 1-col vertical channel list (visibleRows = 7);
    // DOWN moves to channel index 1, RIGHT jumps straight to mini_player when active
    const archiveCtx = makeCtx({
      miniPlayerActive: true,
      sweettvHeaderCount: 4,
    });
    let st: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_grid',
      sweettvSection: 'channels',
      index: 0,
    };
    st = stepFocus(st, 'DOWN', archiveCtx).state;
    expect(st.zone).toBe('sweettv_grid');
    expect(st.index).toBe(1);
    st = stepFocus(st, 'RIGHT', archiveCtx).state;
    expect(st.zone).toBe('mini_player');
    expect(st.index).toBe(0);

    // sweettv_header reaches index 3 (Guide) when sweettvHeaderCount = 4
    let hdr: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_header',
      sweettvSection: 'channels',
      index: 0,
    };
    hdr = stepFocus(hdr, 'RIGHT', archiveCtx).state;
    hdr = stepFocus(hdr, 'RIGHT', archiveCtx).state;
    hdr = stepFocus(hdr, 'RIGHT', archiveCtx).state;
    expect(hdr.zone).toBe('sweettv_header');
    expect(hdr.index).toBe(3);

    // SweetTvScreen catalog (movies, inactive): cols = 6, visibleRows = 2 -> DOWN moves by 6
    const cinemaCtx = makeCtx({ miniPlayerActive: false, sweettvCardsCount: 18 });
    let vod: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_grid',
      sweettvSection: 'movies',
      index: 0,
      gridScrollRow: 0,
    };
    vod = stepFocus(vod, 'DOWN', cinemaCtx).state;
    expect(vod.index).toBe(6);
    expect(vod.gridScrollRow).toBe(0);
    vod = stepFocus(vod, 'DOWN', cinemaCtx).state;
    expect(vod.index).toBe(12);
    expect(vod.gridScrollRow).toBe(1);

    // SweetTvScreen catalog (movies, active MiniPlayer): cols = 4, visibleRows = 2 -> DOWN moves by 4
    const cinemaMiniCtx = makeCtx({ miniPlayerActive: true, sweettvCardsCount: 12 });
    let vodMini: FocusState = {
      ...createInitialFocusState(),
      screen: 'sweettv',
      zone: 'sweettv_grid',
      sweettvSection: 'movies',
      index: 0,
      gridScrollRow: 0,
    };
    vodMini = stepFocus(vodMini, 'DOWN', cinemaMiniCtx).state;
    expect(vodMini.index).toBe(4);
    expect(vodMini.gridScrollRow).toBe(0);
    vodMini = stepFocus(vodMini, 'DOWN', cinemaMiniCtx).state;
    expect(vodMini.index).toBe(8);
    expect(vodMini.gridScrollRow).toBe(1);

    // PlayerOsd player_speed index 6 when playerSpeedCount = 7
    const playerCtx = makeCtx({ playerSpeedCount: 7 });
    let pl: FocusState = {
      ...createInitialFocusState(),
      screen: 'player',
      zone: 'player_speed',
      index: 5,
    };
    pl = stepFocus(pl, 'RIGHT', playerCtx).state;
    expect(pl.index).toBe(6);
  });

  it('recomputes gridScrollRow via ensureValidGridFocus when MiniPlayer toggles grid geometry', () => {
    // Cinema section (shows): index 3 at scrollRow 0 (4 cols, 1 visibleRow) -> MiniPlayer ON (3 cols, 1 visibleRow)
    const cinemaOn = ensureValidGridFocus(
      {
        ...createInitialFocusState(),
        screen: 'sweettv',
        zone: 'sweettv_grid',
        sweettvSection: 'shows',
        index: 3,
        gridScrollRow: 0,
      },
      6,
      'sweettv',
      3,
      1
    );
    expect(cinemaOn.index).toBe(3);
    expect(cinemaOn.gridScrollRow).toBe(1);

    // MiniPlayer turns OFF again (4 cols, 1 visibleRow) -> index 3 returns to row 0
    const cinemaOff = ensureValidGridFocus(cinemaOn, 6, 'sweettv', 4, 1);
    expect(cinemaOff.index).toBe(3);
    expect(cinemaOff.gridScrollRow).toBe(0);

    // YouTube 2-row grid: index 7 at scrollRow 0 (4 cols, 2 visibleRows) -> MiniPlayer ON (3 cols, 2 visibleRows)
    const ytOn = ensureValidGridFocus(
      {
        ...createInitialFocusState(),
        screen: 'youtube',
        zone: 'youtube_grid',
        index: 7,
        gridScrollRow: 0,
      },
      9,
      'youtube',
      3,
      2
    );
    expect(ytOn.index).toBe(7);
    expect(ytOn.gridScrollRow).toBe(1);

    // MiniPlayer turns OFF (4 cols, 2 visibleRows) with 8 items -> maxScrollRow clamps to 0
    const ytOff = ensureValidGridFocus(
      { ...ytOn, index: 7 },
      8,
      'youtube',
      4,
      2
    );
    expect(ytOff.gridScrollRow).toBe(0);
  });

  describe('BVA matrix: grid edges, modal stack, cast/onboarding blocking, and idle wake', () => {
    it.each([
      {
        id: '0-item grid clamps safely to header',
        count: 0,
        index: 0,
        expectedZone: 'sweettv_header',
        expectedIndex: 0,
      },
      {
        id: '1-item grid (L=1) keeps index 0 in grid',
        count: 1,
        index: 0,
        expectedZone: 'sweettv_grid',
        expectedIndex: 0,
      },
      {
        id: 'index == count (L+1) clamps to count - 1',
        count: 5,
        index: 5,
        expectedZone: 'sweettv_grid',
        expectedIndex: 4,
      },
      {
        id: 'negative index clamps to 0',
        count: 5,
        index: -2,
        expectedZone: 'sweettv_grid',
        expectedIndex: 0,
      },
    ])('ensureValidGridFocus: $id', ({ count, index, expectedZone, expectedIndex }) => {
      const next = ensureValidGridFocus(
        {
          ...createInitialFocusState(),
          screen: 'sweettv',
          zone: 'sweettv_grid',
          sweettvSection: 'movies',
          index,
        },
        count,
        'sweettv',
        5,
        1
      );
      expect(next.zone).toBe(expectedZone);
      expect(next.index).toBe(expectedIndex);
    });

    it.each([
      {
        id: 'castBlocking blocks RIGHT without moving focus',
        ctxOverrides: { castBlocking: true },
        key: 'RIGHT' as const,
        expectedEffect: undefined,
      },
      {
        id: 'castBlocking blocks BACK in focus-engine (handled by store overlay)',
        ctxOverrides: { castBlocking: true },
        key: 'BACK' as const,
        expectedEffect: undefined,
      },
      {
        id: 'castBlocking allows HOME to return to Home shell',
        ctxOverrides: { castBlocking: true },
        key: 'HOME' as const,
        expectedEffect: { type: 'NAVIGATE_HOME' },
      },
    ])('$id', ({ ctxOverrides, key, expectedEffect }) => {
      const start: FocusState = {
        ...createInitialFocusState(),
        screen: 'home',
        zone: 'home_apps',
        index: 0,
      };
      const outcome = stepFocus(start, key, makeCtx(ctxOverrides));
      expect(outcome.state.index).toBe(0);
      expect(outcome.effect).toEqual(expectedEffect);
    });

    it('blocks background grid navigation while onboardingActive is true, cycles onboarding buttons, and cancels on BACK', () => {
      const start: FocusState = {
        ...createInitialFocusState(),
        screen: 'sweettv',
        zone: 'sweettv_grid',
        index: 2,
        modalIndex: 0,
      };
      const ctx = makeCtx({ onboardingActive: true });
      const right1 = stepFocus(start, 'RIGHT', ctx);
      expect(right1.state.zone).toBe('sweettv_grid');
      expect(right1.state.index).toBe(2);
      expect(right1.state.modalIndex).toBe(1);
      expect(right1.effect).toBeUndefined();

      const right2 = stepFocus(right1.state, 'RIGHT', ctx);
      expect(right2.state.modalIndex).toBe(2);

      const clampedRight = stepFocus(right2.state, 'RIGHT', ctx);
      expect(clampedRight.state.modalIndex).toBe(2);

      const left = stepFocus(clampedRight.state, 'LEFT', ctx);
      expect(left.state.modalIndex).toBe(1);

      const back = stepFocus(left.state, 'BACK', ctx);
      expect(back.state.modalIndex).toBe(0);
      expect(back.effect).toEqual({ type: 'CANCEL_ONBOARDING' });

      const home = stepFocus(right1.state, 'HOME', ctx);
      expect(home.effect).toEqual({ type: 'NAVIGATE_HOME' });
    });

    it('navigates 2D rows inside search_input modal across presets, TvKeyboard rows, and close action', () => {
      const base = openModalFocus(createInitialFocusState(), 'search_input', 'list', 0);
      const ctx = makeCtx({ modalListCount: 35 });

      // Row 0 (presets 0..4) -> DOWN to Row 1 (keyboard row 0: 5..14)
      const kbRow0 = stepFocus(base, 'DOWN', ctx).state;
      expect(kbRow0.modalIndex).toBe(5);

      const kbRow0Col1 = stepFocus(kbRow0, 'RIGHT', ctx).state;
      expect(kbRow0Col1.modalIndex).toBe(6);

      // DOWN to Row 2 (keyboard row 1: 15..24) preserving column 1 -> index 16
      const kbRow1Col1 = stepFocus(kbRow0Col1, 'DOWN', ctx).state;
      expect(kbRow1Col1.modalIndex).toBe(16);

      // DOWN to Row 3 (keyboard row 2: 25..33) preserving column 1 -> index 26
      const kbRow2Col1 = stepFocus(kbRow1Col1, 'DOWN', ctx).state;
      expect(kbRow2Col1.modalIndex).toBe(26);

      // DOWN to Row 4 (Close button: index 34)
      const closeBtn = stepFocus(kbRow2Col1, 'DOWN', ctx).state;
      expect(closeBtn.modalIndex).toBe(34);
    });

    it('supports nested modal stack push/pop restoring prior modal then underlying grid', () => {
      const base: FocusState = {
        ...createInitialFocusState(),
        screen: 'sweettv',
        zone: 'sweettv_grid',
        index: 4,
      };
      const m1 = openModalFocus(base, 'series_detail', 'actions', 1);
      const m2 = openModalFocus(m1, 'guide', 'list', 3);
      expect(getActiveModal(m2)).toBe('guide');

      const afterFirstBack = stepFocus(m2, 'BACK', makeCtx()).state;
      expect(getActiveModal(afterFirstBack)).toBe('series_detail');
      expect(afterFirstBack.modalZone).toBe('list');
      expect(afterFirstBack.modalIndex).toBe(0);

      const afterSecondBack = stepFocus(afterFirstBack, 'BACK', makeCtx()).state;
      expect(getActiveModal(afterSecondBack)).toBeNull();
      expect(afterSecondBack.zone).toBe('sweettv_grid');
      expect(afterSecondBack.index).toBe(4);
    });

    it('consumes first key on Home idleDimmed purely as wake without moving focus or activating app', () => {
      const idleHome: FocusState = {
        ...createInitialFocusState(),
        screen: 'home',
        zone: 'home_apps',
        index: 0,
        idleDimmed: true,
      };
      const woken = stepFocus(idleHome, 'OK', makeCtx());
      expect(woken.state.idleDimmed).toBe(false);
      expect(woken.state.screen).toBe('home');
      expect(woken.state.index).toBe(0);
      expect(woken.effect).toBeUndefined();
    });
  });
});
