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
import {
  createHostRoot,
  type ColorRgba,
  type HostElement,
  type HostRootConfig,
  type TextureKey,
  type UiFrame,
} from "../../ui-react-host/src/index.ts";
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
  readonly screen: "Home" | "Channels" | "Movies";
  readonly title: string;
  readonly rails: readonly RailSpec[];
  readonly focus: FocusState;
}

export interface DetailScreenInput {
  readonly item: MediaItem;
  readonly focus: FocusState;
  readonly actionLabel?: string;
}
export interface DetailScreenSpec {
  readonly kind: "screen";
  readonly screen: "Detail";
  readonly title: string;
  readonly item: CardSpec;
  readonly action: ButtonSpec;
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
  readonly screen: "Player" | "PlayerOsd";
  readonly viewModel: PlayerViewModel;
  readonly audio: AudioViewModel;
  readonly focus: FocusState;
  readonly hasCornerClock: false;
  readonly progressRatio: number;
}

export type TvScreenSpec =
  | HomeScreenSpec | DetailScreenSpec | CatalogScreenSpec | SearchScreenSpec
  | SettingsScreenSpec | PlayerScreenSpec | ErrorScreenSpec | EmptyScreenSpec;

export interface AssetPixelData {
  readonly width: number;
  readonly height: number;
  readonly pixels: Uint8Array;
}

export interface RenderScreenOptions {
  readonly readAssetPixel?: (id: string, variant: string) => AssetPixelData | null;
  readonly atlasPage?: number;
}

export interface FontAtlasPage {
  readonly index: number;
  readonly width: number;
  readonly height: number;
  readonly pixels: Uint8Array;
}

export type SurfaceResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly error: { readonly ContextReset: { readonly new_epoch: number } } | unknown };

export interface SubmitWithContextResetInput {
  readonly screen: TvScreenSpec;
  readonly viewport: HostRootConfig;
  readonly fontAtlasPages: readonly FontAtlasPage[];
  readonly readAssetPixel: (id: string, variant: string) => AssetPixelData | null;
  readonly uploadTexture: (
    epoch: number,
    key: TextureKey,
    width: number,
    height: number,
    format: "Alpha8" | "Rgba8",
    bytes: Uint8Array,
  ) => SurfaceResult;
  readonly submitUiFrame: (frame: UiFrame) => SurfaceResult;
}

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
  return { r: 0, g: 0, b: 0, a: 255 };
}

const COLOR_BG = parseColor(COLORS.background);
const COLOR_SURFACE = parseColor(COLORS.surface);
const COLOR_SURFACE_RAISED = parseColor(COLORS.surfaceRaised);
const COLOR_ACCENT = parseColor(COLORS.accent);
const COLOR_FOCUS_RING = parseColor(COLORS.focusRing);
const COLOR_DANGER = parseColor(COLORS.danger);
const COLOR_SHADOW = parseColor("rgba(0, 0, 0, 0.35)");
const COLOR_WHITE = parseColor(COLORS.textPrimary);
const FULL_UV = { u0: 0, v0: 0, u1: 1, v1: 1 };

export function createEmptyScreen(input: EmptyScreenInput): EmptyScreenSpec {
  return { kind: "screen", screen: "Empty", title: input.title, message: input.message };
}

export function createErrorScreen(input: ErrorScreenInput): ErrorScreenSpec {
  return {
    kind: "screen",
    screen: "Error",
    title: input.title,
    message: input.message,
    retryAction: input.retryLabel
      ? createButtonSpec({ id: "retry", label: input.retryLabel, focused: true })
      : undefined,
  };
}

function buildItemRailScreen(
  screen: "Home" | "Channels" | "Movies",
  input: HomeScreenInput,
  fallbackTitle: string,
): HomeScreenSpec {
  const groups: Record<string, MediaItem[]> = {};
  for (const item of input.items) {
    const key = item.category ?? item.kind;
    (groups[key] ??= []).push(item);
  }
  return {
    kind: "screen",
    screen,
    title: input.title ?? fallbackTitle,
    rails: buildGroupedRails(groups, input.focus),
    focus: input.focus,
  };
}

export function createHomeScreen(input: HomeScreenInput): HomeScreenSpec {
  return buildItemRailScreen("Home", input, "Home");
}

export function createChannelsScreen(input: HomeScreenInput): HomeScreenSpec {
  const channels = input.items.filter((i) => i.kind === "Channel");
  return buildItemRailScreen("Channels", { ...input, items: channels.length > 0 ? channels : input.items }, "Channels");
}

export function createMoviesScreen(input: HomeScreenInput): HomeScreenSpec {
  const movies = input.items.filter((i) => i.kind === "Movie");
  return buildItemRailScreen("Movies", { ...input, items: movies.length > 0 ? movies : input.items }, "Movies");
}

export function createDetailScreen(input: DetailScreenInput): DetailScreenSpec {
  return {
    kind: "screen",
    screen: "Detail",
    title: input.item.title,
    item: createCardSpec({ ...toMediaCardInput(input.item), focused: false }),
    action: createButtonSpec({ id: "play", label: input.actionLabel ?? "Play", focused: true }),
    focus: input.focus,
  };
}

export function createCatalogScreen(input: CatalogScreenInput): CatalogScreenSpec {
  const viewModel = selectCatalogViewModel(input.items, input.filter);
  return {
    kind: "screen",
    screen: "Catalog",
    title: input.title ?? "Catalog",
    viewModel,
    rails: buildGroupedRails(viewModel.groups, input.focus),
    focus: input.focus,
    emptyState: viewModel.total === 0
      ? createEmptyScreen({ title: "No titles found", message: "Adjust filters to see more content." })
      : undefined,
  };
}

export function createSearchScreen(input: SearchScreenInput): SearchScreenSpec {
  const needle = input.query.trim().toLowerCase();
  const matched = needle.length === 0
    ? [...input.items]
    : input.items.filter((item) =>
      item.title.toLowerCase().includes(needle) || (item.category ?? "").toLowerCase().includes(needle),
    );
  const results = matched.map((item, index) =>
    createCardSpec({ ...toMediaCardInput(item), focused: resolvePaneFocus(input.focus, "detail", index) }),
  );
  return {
    kind: "screen",
    screen: "Search",
    title: input.title ?? "Search",
    query: input.query,
    results,
    focus: input.focus,
    emptyState: results.length === 0
      ? createEmptyScreen({ title: "No matches", message: `No results for "${input.query}".` })
      : undefined,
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
    createCardSpec({ id: itemId, title: itemId, focused: detailActive && resolvePaneFocus(input.focus, "detail", index) }),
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

function buildPlayerScreen(screen: "Player" | "PlayerOsd", input: PlayerScreenInput): PlayerScreenSpec {
  const duration = input.player.duration_sec;
  const progressRatio = duration !== null && duration > 0 ? Math.max(0, Math.min(1, input.player.position_sec / duration)) : 0;
  return {
    kind: "screen",
    screen,
    viewModel: input.player,
    audio: input.audio,
    focus: input.focus,
    hasCornerClock: false,
    progressRatio,
  };
}

export function createPlayerScreen(input: PlayerScreenInput): PlayerScreenSpec {
  return buildPlayerScreen("Player", input);
}

export function createPlayerOsdScreen(input: PlayerScreenInput): PlayerScreenSpec {
  return buildPlayerScreen("PlayerOsd", input);
}

function glyphElement(x: number, y: number, width: number, height: number, atlasPage: number): HostElement {
  return {
    type: "textured-quad",
    props: { x, y, width: Math.max(1, width), height: Math.max(1, height), key: { GlyphAtlas: atlasPage }, src_uv: FULL_UV, tint: COLOR_WHITE },
  };
}

function posterOrPlaceholder(id: string, x: number, y: number, width: number, height: number, options?: RenderScreenOptions): HostElement {
  const pixel = options?.readAssetPixel ? options.readAssetPixel(id, "Poster") : null;
  if (pixel) {
    return {
      type: "textured-quad",
      props: { x, y, width: Math.max(40, width), height: Math.max(40, height), key: { Asset: { id, variant: "Poster" } }, src_uv: FULL_UV, tint: COLOR_WHITE },
    };
  }
  return {
    type: "rect",
    props: { x, y, width: Math.max(40, width), height: Math.max(40, height), color: COLOR_SURFACE, radius: RADII.sm },
  };
}

function renderCardElement(card: CardSpec, x: number, y: number, width: number, height: number, options?: RenderScreenOptions): HostElement[] {
  const shadow: HostElement = card.focused
    ? { type: "shadow", props: { x: Math.max(0, x - 4), y: Math.max(0, y - 4), width: width + 8, height: height + 8, color: COLOR_FOCUS_RING, spread: 6, radius: RADII.md } }
    : { type: "shadow", props: { x, y: y + 2, width, height, color: COLOR_SHADOW, spread: 4, radius: RADII.md } };
  const body: HostElement = {
    type: "clip",
    props: { x, y, width, height },
    children: [
      { type: "rect", props: { x, y, width, height, color: card.focused ? COLOR_SURFACE_RAISED : COLOR_SURFACE, radius: RADII.md } },
      posterOrPlaceholder(card.id, x + 8, y + 8, Math.max(40, width - 16), Math.max(40, height - 44), options),
      glyphElement(x + 8, y + Math.max(8, height - 28), Math.max(40, width - 16), 20, options?.atlasPage ?? 0),
    ],
  };
  return [shadow, body];
}

export function renderScreenToHostElement(screen: TvScreenSpec, viewport: HostRootConfig, options?: RenderScreenOptions): HostElement {
  const safeX = SPACING.safeX;
  const safeY = SPACING.safeY;
  const atlasPage = options?.atlasPage ?? 0;
  const contentWidth = Math.max(1, viewport.width - safeX * 2);
  const children: HostElement[] = [
    { type: "linear-gradient", props: { x: 0, y: 0, width: viewport.width, height: viewport.height, start: COLOR_BG, end: COLOR_SURFACE, angle_deg: 180 } },
  ];

  if (screen.screen === "Home" || screen.screen === "Channels" || screen.screen === "Movies" || screen.screen === "Catalog") {
    const cardWidth = Math.max(120, Math.floor((contentWidth - SPACING.md * 3) / 4));
    let cursorY = safeY;
    for (const rail of screen.rails) {
      let cursorX = safeX;
      for (const card of rail.items) {
        if (cursorX + cardWidth > viewport.width) break;
        children.push(...renderCardElement(card, cursorX, cursorY, cardWidth, 160, options));
        cursorX += cardWidth + SPACING.md;
      }
      cursorY += 160 + SPACING.xl;
      if (cursorY >= viewport.height) break;
    }
  } else if (screen.screen === "Detail") {
    children.push(...renderCardElement(screen.item, safeX, safeY, 320, 420, options));
    children.push(glyphElement(safeX + 360, safeY + 24, 320, 36, atlasPage));
  } else if (screen.screen === "Search") {
    const cardWidth = Math.max(120, Math.floor((contentWidth - SPACING.md * 3) / 4));
    let cursorX = safeX;
    for (const card of screen.results) {
      if (cursorX + cardWidth > viewport.width) break;
      children.push(...renderCardElement(card, cursorX, safeY + 80, cardWidth, 160, options));
      cursorX += cardWidth + SPACING.md;
    }
  } else if (screen.screen === "Settings") {
    const leftWidth = Math.max(1, Math.floor(viewport.width / 3));
    const rightWidth = Math.max(1, viewport.width - leftWidth);
    const leftChildren: HostElement[] = screen.rail.items.flatMap((item, i) => [
      { type: "rect", props: { x: safeX, y: safeY + i * 84, width: Math.max(40, leftWidth - safeX - SPACING.md), height: 72, color: item.focused ? COLOR_SURFACE_RAISED : COLOR_SURFACE, radius: RADII.md } },
      glyphElement(safeX + 16, safeY + i * 84 + 24, 160, 24, atlasPage),
    ]);
    const rightChildren: HostElement[] = screen.detail.items.flatMap((item, i) => [
      { type: "rect", props: { x: leftWidth + SPACING.lg, y: safeY + i * 84, width: Math.max(40, rightWidth - safeX - SPACING.lg), height: 72, color: item.focused ? COLOR_SURFACE_RAISED : COLOR_SURFACE, radius: RADII.md } },
      glyphElement(leftWidth + SPACING.lg + 16, safeY + i * 84 + 24, 220, 24, atlasPage),
    ]);
    children.push(
      { type: "shadow", props: { x: 0, y: 0, width: leftWidth, height: viewport.height, color: COLOR_SHADOW, spread: 4, radius: RADII.none } },
      { type: "clip", props: { x: 0, y: 0, width: leftWidth, height: viewport.height }, children: leftChildren },
      { type: "shadow", props: { x: leftWidth, y: 0, width: rightWidth, height: viewport.height, color: COLOR_SHADOW, spread: 4, radius: RADII.none } },
      { type: "clip", props: { x: leftWidth, y: 0, width: rightWidth, height: viewport.height }, children: rightChildren },
    );
  } else if (screen.screen === "Player" || screen.screen === "PlayerOsd") {
    const barY = Math.max(0, viewport.height - safeY - 12);
    const fillWidth = Math.round(contentWidth * screen.progressRatio);
    children.push(glyphElement(safeX, Math.max(0, barY - 48), 280, 28, atlasPage));
    children.push({ type: "rect", props: { x: safeX, y: barY, width: contentWidth, height: 12, color: COLOR_SURFACE_RAISED, radius: RADII.xs } });
    if (fillWidth > 0) {
      children.push({ type: "rect", props: { x: safeX, y: barY, width: fillWidth, height: 12, color: COLOR_ACCENT, radius: RADII.xs } });
    }
  } else {
    const panelWidth = Math.min(contentWidth, 640);
    const panelX = Math.max(0, Math.floor((viewport.width - panelWidth) / 2));
    const panelY = Math.max(0, Math.floor((viewport.height - 220) / 2));
    children.push({ type: "rect", props: { x: panelX, y: panelY, width: panelWidth, height: 220, color: screen.screen === "Error" ? COLOR_DANGER : COLOR_SURFACE_RAISED, radius: RADII.lg } });
  }

  return { type: "rect", props: { x: 0, y: 0, width: viewport.width, height: viewport.height, color: COLOR_BG, radius: RADII.none }, children };
}

function extractContextResetEpoch(res: SurfaceResult): number | null {
  if (res.ok || !res.error || typeof res.error !== "object") return null;
  const err = res.error as { ContextReset?: { new_epoch?: number } };
  return typeof err.ContextReset?.new_epoch === "number" ? err.ContextReset.new_epoch : null;
}

export function submitFrameWithContextReset(input: SubmitWithContextResetInput): UiFrame {
  let epoch = input.viewport.surface_epoch;
  for (let attempt = 0; attempt < 3; attempt++) {
    const hits = new Map<string, { id: string; variant: string; data: AssetPixelData }>();
    const vp: HostRootConfig = { width: input.viewport.width, height: input.viewport.height, surface_epoch: epoch };
    const tree = renderScreenToHostElement(input.screen, vp, {
      readAssetPixel: (id, variant) => {
        const data = input.readAssetPixel(id, variant);
        if (data) hits.set(`${id}:${variant}`, { id, variant, data });
        return data;
      },
    });
    const frame = createHostRoot(vp).mount(tree);
    let resetEpoch: number | null = null;
    for (const page of input.fontAtlasPages) {
      const r = input.uploadTexture(epoch, { GlyphAtlas: page.index }, page.width, page.height, "Alpha8", page.pixels);
      resetEpoch = extractContextResetEpoch(r);
      if (resetEpoch !== null) break;
      if (!r.ok) {
        throw new Error(`uploadTexture failed: ${JSON.stringify(r.error)}`);
      }
    }
    if (resetEpoch === null) {
      for (const hit of hits.values()) {
        const r = input.uploadTexture(epoch, { Asset: { id: hit.id, variant: hit.variant as "Poster" } }, hit.data.width, hit.data.height, "Rgba8", hit.data.pixels);
        resetEpoch = extractContextResetEpoch(r);
        if (resetEpoch !== null) break;
        if (!r.ok) {
          throw new Error(`uploadTexture failed: ${JSON.stringify(r.error)}`);
        }
      }
    }
    if (resetEpoch !== null) {
      epoch = resetEpoch;
      continue;
    }
    const sub = input.submitUiFrame(frame);
    if (sub.ok) return frame;
    resetEpoch = extractContextResetEpoch(sub);
    if (resetEpoch !== null) {
      epoch = resetEpoch;
      continue;
    }
    throw new Error(`submitUiFrame failed: ${JSON.stringify(sub.error)}`);
  }
  throw new Error(`ContextReset retry limit exceeded at epoch ${epoch}`);
}
