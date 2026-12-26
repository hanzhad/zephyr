import type { MediaItem } from "../../contracts-ts/src/index.ts";
import type { FocusPane, FocusState } from "../../ui-focus/src/index.ts";
import {
  createButtonSpec,
  createCardSpec,
  createRailSpec,
  resolvePaneFocus,
  type ButtonSpec,
  type CardSpec,
  type RailSpec,
} from "../../ui-kit-tv/src/index.ts";
import type { ColorRgba, HostElement, HostRootConfig } from "../../ui-react-host/src/index.ts";
import { COLORS, RADII, SPACING } from "../../ui-tokens/src/index.ts";
import {
  selectCatalogViewModel,
  type AudioViewModel,
  type CatalogFilter,
  type CatalogViewModel,
  type PlayerViewModel,
} from "../../ui-viewmodels/src/index.ts";

export interface SettingsSectionSpec {
  readonly id: string;
  readonly label: string;
  readonly items: readonly string[];
}

export interface EmptyScreenInput { readonly title: string; readonly message: string }
export interface EmptyScreenSpec extends EmptyScreenInput {
  readonly kind: "screen";
  readonly screen: "Empty";
}

export interface ErrorScreenInput {
  readonly title: string;
  readonly message: string;
  readonly retryLabel?: string;
}
export interface ErrorScreenSpec {
  readonly kind: "screen";
  readonly screen: "Error";
  readonly title: string;
  readonly message: string;
  readonly retryAction?: ButtonSpec;
}

export interface HomeScreenInput {
  readonly items: readonly MediaItem[];
  readonly focus: FocusState;
  readonly title?: string;
}
export interface HomeScreenSpec {
  readonly kind: "screen";
  readonly screen: "Home";
  readonly title: string;
  readonly rails: readonly RailSpec[];
  readonly focus: FocusState;
}

export interface CatalogScreenInput {
  readonly items: readonly MediaItem[];
  readonly filter?: CatalogFilter;
  readonly focus: FocusState;
  readonly title?: string;
}
export interface CatalogScreenSpec {
  readonly kind: "screen";
  readonly screen: "Catalog";
  readonly title: string;
  readonly viewModel: CatalogViewModel;
  readonly rails: readonly RailSpec[];
  readonly focus: FocusState;
  readonly emptyState?: EmptyScreenSpec;
}

export interface SearchScreenInput {
  readonly items: readonly MediaItem[];
  readonly query: string;
  readonly focus: FocusState;
  readonly title?: string;
}
export interface SearchScreenSpec {
  readonly kind: "screen";
  readonly screen: "Search";
  readonly title: string;
  readonly query: string;
  readonly results: readonly CardSpec[];
  readonly focus: FocusState;
  readonly emptyState?: EmptyScreenSpec;
}

export interface SettingsDetailPaneSpec {
  readonly id: string;
  readonly title: string;
  readonly active: boolean;
  readonly focusedIndex: number;
  readonly items: readonly CardSpec[];
}
export interface SettingsScreenInput {
  readonly sections: readonly SettingsSectionSpec[];
  readonly focus: FocusState;
}
export interface SettingsScreenSpec {
  readonly kind: "screen";
  readonly screen: "Settings";
  readonly activePane: FocusPane;
  readonly rail: RailSpec;
  readonly detail: SettingsDetailPaneSpec;
  readonly focus: FocusState;
}

export interface PlayerScreenInput {
  readonly player: PlayerViewModel;
  readonly audio: AudioViewModel;
  readonly focus: FocusState;
}
export interface PlayerScreenSpec {
  readonly kind: "screen";
  readonly screen: "Player";
  readonly viewModel: PlayerViewModel;
  readonly audio: AudioViewModel;
  readonly focus: FocusState;
  readonly hasCornerClock: false;
  readonly progressRatio: number;
}

export type TvScreenSpec =
  | HomeScreenSpec | CatalogScreenSpec | SearchScreenSpec
  | SettingsScreenSpec | PlayerScreenSpec | ErrorScreenSpec | EmptyScreenSpec;

function clampIndex(index: number, length: number): number {
  return length <= 0 ? 0 : Math.max(0, Math.min(index, length - 1));
}

function toMediaCardInput(item: MediaItem) {
  return { id: item.id, title: item.title, subtitle: item.category ?? item.kind };
}

function buildGroupedRails(groups: Record<string, MediaItem[]>, focus: FocusState): readonly RailSpec[] {
  const entries = Object.entries(groups);
  return entries.map(([category, groupItems], index) =>
    createRailSpec({
      id: "rail-" + category.toLowerCase().replace(/[^a-z0-9]+/g, "-"),
      title: category,
      items: groupItems.map(toMediaCardInput),
      active: focus.activePane === "rail" && clampIndex(focus.railIndex, entries.length) === index,
      focusedIndex: clampIndex(focus.detailIndex, groupItems.length),
    }),
  );
}

function parseColor(value: string): ColorRgba {
  if (value.startsWith("#") && value.length === 7) {
    return {
      r: parseInt(value.slice(1, 3), 16),
      g: parseInt(value.slice(3, 5), 16),
      b: parseInt(value.slice(5, 7), 16),
      a: 255,
    };
  }
  const m = value.match(/rgba\(\s*(\d+),\s*(\d+),\s*(\d+),\s*([\d.]+)\s*\)/i);
  if (m) {
    return {
      r: Number(m[1]),
      g: Number(m[2]),
      b: Number(m[3]),
      a: Math.round(Math.max(0, Math.min(1, Number(m[4]))) * 255),
    };
  }
  return { r: 20, g: 25, b: 35, a: 255 };
}

const COLOR_BG = parseColor(COLORS.background);
const COLOR_SURFACE = parseColor(COLORS.surface);
const COLOR_SURFACE_RAISED = parseColor(COLORS.surfaceRaised);
const COLOR_FOCUS_RING = parseColor(COLORS.focusRing);
const COLOR_ACCENT = parseColor(COLORS.accent);
const COLOR_DANGER = parseColor(COLORS.danger);
const COLOR_SHADOW = parseColor("rgba(0, 0, 0, 0.35)");

export function createEmptyScreen(input: EmptyScreenInput): EmptyScreenSpec {
  return { kind: "screen", screen: "Empty", title: input.title, message: input.message };
}

export function createErrorScreen(input: ErrorScreenInput): ErrorScreenSpec {
  return {
    kind: "screen",
    screen: "Error",
    title: input.title,
    message: input.message,
    ...(input.retryLabel !== undefined
      ? { retryAction: createButtonSpec({ id: "error-retry", label: input.retryLabel, variant: "primary", focused: true }) }
      : {}),
  };
}

export function createHomeScreen(input: HomeScreenInput): HomeScreenSpec {
  const vm = selectCatalogViewModel(input.items);
  const totalRails = input.items.length > 0 ? 1 + Object.keys(vm.groups).length : 1;
  const activeRailIndex = clampIndex(input.focus.railIndex, totalRails);
  const featured = createRailSpec({
    id: "featured",
    title: "Featured",
    items: input.items.map(toMediaCardInput),
    active: input.focus.activePane === "rail" && activeRailIndex === 0,
    focusedIndex: clampIndex(input.focus.detailIndex, input.items.length),
  });
  const categoryRails = buildGroupedRails(vm.groups, {
    ...input.focus,
    activePane: activeRailIndex === 0 ? "detail" : input.focus.activePane,
    railIndex: Math.max(0, activeRailIndex - 1),
  });
  return {
    kind: "screen",
    screen: "Home",
    title: input.title ?? "Home",
    rails: input.items.length > 0 ? [featured, ...categoryRails] : [featured],
    focus: input.focus,
  };
}

export function createCatalogScreen(input: CatalogScreenInput): CatalogScreenSpec {
  const viewModel = selectCatalogViewModel(input.items, input.filter);
  const rails = buildGroupedRails(viewModel.groups, input.focus);
  const emptyState =
    viewModel.total === 0
      ? createEmptyScreen({ title: "No matching titles", message: "Try another category or filter." })
      : undefined;
  return {
    kind: "screen",
    screen: "Catalog",
    title: input.title ?? "Catalog",
    viewModel,
    rails,
    focus: input.focus,
    ...(emptyState ? { emptyState } : {}),
  };
}

export function createSearchScreen(input: SearchScreenInput): SearchScreenSpec {
  const viewModel = selectCatalogViewModel(input.items, { query: input.query });
  const results = viewModel.items.map((item, index) =>
    createCardSpec({ ...toMediaCardInput(item), focused: resolvePaneFocus(input.focus, "detail", index) }),
  );
  const emptyState =
    results.length === 0
      ? createEmptyScreen({ title: "No search results", message: "No titles matched your query." })
      : undefined;
  return {
    kind: "screen",
    screen: "Search",
    title: input.title ?? "Search",
    query: input.query,
    results,
    focus: input.focus,
    ...(emptyState ? { emptyState } : {}),
  };
}

export function createSettingsScreen(input: SettingsScreenInput): SettingsScreenSpec {
  const activeRailIndex = clampIndex(input.focus.railIndex, input.sections.length);
  const activeSection = input.sections[activeRailIndex];
  const railActive = input.focus.activePane === "rail";
  const detailActive = input.focus.activePane === "detail";
  const rail = createRailSpec({
    id: "settings-rail",
    title: "Settings",
    items: input.sections.map((section) => ({
      id: section.id,
      title: section.label,
      subtitle: `${section.items.length} options`,
    })),
    active: railActive,
    focusedIndex: activeRailIndex,
  });
  const detailItems = (activeSection?.items ?? []).map((itemId, index) =>
    createCardSpec({
      id: itemId,
      title: itemId,
      focused: detailActive && resolvePaneFocus(input.focus, "detail", index),
    }),
  );
  return {
    kind: "screen",
    screen: "Settings",
    activePane: input.focus.activePane,
    rail,
    detail: {
      id: activeSection?.id ?? "settings-detail",
      title: activeSection?.label ?? "Details",
      active: detailActive,
      focusedIndex: clampIndex(input.focus.detailIndex, detailItems.length),
      items: detailItems,
    },
    focus: input.focus,
  };
}

export function createPlayerScreen(input: PlayerScreenInput): PlayerScreenSpec {
  const duration = input.player.duration_sec;
  const progressRatio =
    duration !== null && duration > 0 ? Math.max(0, Math.min(1, input.player.position_sec / duration)) : 0;
  return {
    kind: "screen",
    screen: "Player",
    viewModel: input.player,
    audio: input.audio,
    focus: input.focus,
    hasCornerClock: false,
    progressRatio,
  };
}

function renderCardElement(card: CardSpec, x: number, y: number, width: number, height: number): HostElement[] {
  const shadow: HostElement = card.focused
    ? { type: "shadow", props: { x: Math.max(0, x - 4), y: Math.max(0, y - 4), width: width + 8, height: height + 8, color: COLOR_FOCUS_RING, spread: 6, radius: RADII.md } }
    : { type: "shadow", props: { x, y: y + 2, width, height, color: COLOR_SHADOW, spread: 4, radius: RADII.md } };
  const body: HostElement = {
    type: "clip",
    props: { x, y, width, height },
    children: [
      { type: "rect", props: { x, y, width, height, color: card.focused ? COLOR_SURFACE_RAISED : COLOR_SURFACE, radius: RADII.md } },
    ],
  };
  return [shadow, body];
}

export function renderScreenToHostElement(screen: TvScreenSpec, viewport: HostRootConfig): HostElement {
  const safeX = SPACING.safeX;
  const safeY = SPACING.safeY;
  const contentWidth = Math.max(1, viewport.width - safeX * 2);
  const children: HostElement[] = [
    {
      type: "linear-gradient",
      props: { x: 0, y: 0, width: viewport.width, height: viewport.height, start: COLOR_BG, end: COLOR_SURFACE, angle_deg: 180 },
    },
  ];

  if (screen.screen === "Home" || screen.screen === "Catalog") {
    const cardWidth = Math.max(120, Math.floor((contentWidth - SPACING.md * 3) / 4));
    let cursorY = safeY;
    for (const rail of screen.rails) {
      let cursorX = safeX;
      for (const card of rail.items) {
        if (cursorX + cardWidth > viewport.width) break;
        children.push(...renderCardElement(card, cursorX, cursorY, cardWidth, 160));
        cursorX += cardWidth + SPACING.md;
      }
      cursorY += 160 + SPACING.xl;
      if (cursorY >= viewport.height) break;
    }
  } else if (screen.screen === "Search") {
    const cardWidth = Math.max(120, Math.floor((contentWidth - SPACING.md * 3) / 4));
    let cursorX = safeX;
    for (const card of screen.results) {
      if (cursorX + cardWidth > viewport.width) break;
      children.push(...renderCardElement(card, cursorX, safeY + 80, cardWidth, 160));
      cursorX += cardWidth + SPACING.md;
    }
  } else if (screen.screen === "Settings") {
    const railWidth = Math.max(240, Math.floor(contentWidth * 0.3));
    const detailX = safeX + railWidth + SPACING.lg;
    const detailWidth = Math.max(240, contentWidth - railWidth - SPACING.lg);
    screen.rail.items.forEach((item, index) => children.push(...renderCardElement(item, safeX, safeY + index * 84, railWidth, 72)));
    screen.detail.items.forEach((item, index) => children.push(...renderCardElement(item, detailX, safeY + index * 84, detailWidth, 72)));
  } else if (screen.screen === "Player") {
    const barY = Math.max(0, viewport.height - safeY - 12);
    const fillWidth = Math.round(contentWidth * screen.progressRatio);
    children.push({ type: "rect", props: { x: safeX, y: barY, width: contentWidth, height: 12, color: COLOR_SURFACE_RAISED, radius: RADII.xs } });
    if (fillWidth > 0) {
      children.push({ type: "rect", props: { x: safeX, y: barY, width: fillWidth, height: 12, color: COLOR_ACCENT, radius: RADII.xs } });
    }
  } else {
    const panelWidth = Math.min(contentWidth, 640);
    const panelX = Math.max(0, Math.floor((viewport.width - panelWidth) / 2));
    const panelY = Math.max(0, Math.floor((viewport.height - 220) / 2));
    children.push({
      type: "rect",
      props: { x: panelX, y: panelY, width: panelWidth, height: 220, color: screen.screen === "Error" ? COLOR_DANGER : COLOR_SURFACE_RAISED, radius: RADII.lg },
    });
  }

  return {
    type: "rect",
    props: { x: 0, y: 0, width: viewport.width, height: viewport.height, color: COLOR_BG, radius: RADII.none },
    children,
  };
}
