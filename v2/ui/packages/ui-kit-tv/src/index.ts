import {
  COLORS,
  ELEVATION,
  RADII,
  SPACING,
  TYPOGRAPHY,
} from "../../ui-tokens/src/index.ts";
import type { FocusPane, FocusState } from "../../ui-focus/src/index.ts";

export type ElevationSpec = (typeof ELEVATION)[keyof typeof ELEVATION];

export type ButtonVariant = "primary" | "secondary" | "danger" | "ghost";

export interface ButtonInput {
  readonly id: string;
  readonly label: string;
  readonly variant?: ButtonVariant;
  readonly focused?: boolean;
  readonly disabled?: boolean;
}

export interface ButtonStyle {
  readonly backgroundColor: string;
  readonly color: string;
  readonly borderColor: string;
  readonly borderRadius: number;
  readonly fontFamily: string;
  readonly fontSize: number;
  readonly lineHeight: number;
  readonly fontWeight: number;
  readonly paddingX: number;
  readonly paddingY: number;
  readonly elevation: ElevationSpec;
}

export interface ButtonSpec {
  readonly kind: "button";
  readonly id: string;
  readonly label: string;
  readonly variant: ButtonVariant;
  readonly focused: boolean;
  readonly disabled: boolean;
  readonly style: ButtonStyle;
}

export interface CardInput {
  readonly id: string;
  readonly title: string;
  readonly subtitle?: string;
  readonly focused?: boolean;
}

export interface CardStyle {
  readonly backgroundColor: string;
  readonly borderColor: string;
  readonly titleColor: string;
  readonly subtitleColor: string;
  readonly fontFamily: string;
  readonly titleFontSize: number;
  readonly subtitleFontSize: number;
  readonly borderRadius: number;
  readonly padding: number;
  readonly elevation: ElevationSpec;
}

export interface CardSpec {
  readonly kind: "card";
  readonly id: string;
  readonly title: string;
  readonly subtitle?: string;
  readonly focused: boolean;
  readonly style: CardStyle;
}

export interface RailInput {
  readonly id: string;
  readonly title: string;
  readonly items: readonly CardInput[];
  readonly focusedIndex?: number;
  readonly active?: boolean;
}

export interface RailStyle {
  readonly gap: number;
  readonly paddingX: number;
  readonly paddingY: number;
  readonly titleColor: string;
  readonly fontFamily: string;
  readonly titleFontSize: number;
}

export interface RailSpec {
  readonly kind: "rail";
  readonly id: string;
  readonly title: string;
  readonly active: boolean;
  readonly focusedIndex: number;
  readonly items: readonly CardSpec[];
  readonly style: RailStyle;
}

export interface ModalInput {
  readonly id: string;
  readonly title: string;
  readonly body: string;
  readonly open?: boolean;
  readonly actions?: readonly ButtonInput[];
}

export interface ModalStyle {
  readonly scrimColor: string;
  readonly backgroundColor: string;
  readonly borderColor: string;
  readonly titleColor: string;
  readonly bodyColor: string;
  readonly fontFamily: string;
  readonly titleFontSize: number;
  readonly bodyFontSize: number;
  readonly borderRadius: number;
  readonly padding: number;
  readonly elevation: ElevationSpec;
}

export interface ModalSpec {
  readonly kind: "modal";
  readonly id: string;
  readonly title: string;
  readonly body: string;
  readonly open: boolean;
  readonly actions: readonly ButtonSpec[];
  readonly style: ModalStyle;
}

export interface FocusRingInput {
  readonly visible?: boolean;
  readonly radius?: number;
  readonly width?: number;
}

export interface FocusRingSpec {
  readonly kind: "focus-ring";
  readonly visible: boolean;
  readonly color: string;
  readonly radius: number;
  readonly width: number;
  readonly elevation: ElevationSpec;
}

export interface PosterInput {
  readonly id: string;
  readonly title: string;
  readonly imageUrl: string;
  readonly focused?: boolean;
}

export interface PosterStyle {
  readonly backgroundColor: string;
  readonly borderColor: string;
  readonly titleColor: string;
  readonly fontFamily: string;
  readonly titleFontSize: number;
  readonly borderRadius: number;
  readonly elevation: ElevationSpec;
}

export interface PosterSpec {
  readonly kind: "poster";
  readonly id: string;
  readonly title: string;
  readonly imageUrl: string;
  readonly focused: boolean;
  readonly style: PosterStyle;
}

export type TextVariant = keyof typeof TYPOGRAPHY.sizes;

export interface TextInput {
  readonly id: string;
  readonly text: string;
  readonly variant?: TextVariant;
  readonly color?: string;
}

export interface TextStyle {
  readonly fontFamily: string;
  readonly fontSize: number;
  readonly lineHeight: number;
  readonly color: string;
}

export interface TextSpec {
  readonly kind: "text";
  readonly id: string;
  readonly text: string;
  readonly variant: TextVariant;
  readonly style: TextStyle;
}

function resolveButtonPalette(variant: ButtonVariant): {
  backgroundColor: string;
  color: string;
  borderColor: string;
} {
  switch (variant) {
    case "secondary":
      return {
        backgroundColor: COLORS.surfaceRaised,
        color: COLORS.textPrimary,
        borderColor: COLORS.border,
      };
    case "danger":
      return {
        backgroundColor: COLORS.danger,
        color: COLORS.textPrimary,
        borderColor: COLORS.danger,
      };
    case "ghost":
      return {
        backgroundColor: COLORS.transparent,
        color: COLORS.textPrimary,
        borderColor: COLORS.borderSubtle,
      };
    case "primary":
    default:
      return {
        backgroundColor: COLORS.accent,
        color: COLORS.textPrimary,
        borderColor: COLORS.accentStrong,
      };
  }
}

export function createButtonSpec(input: ButtonInput): ButtonSpec {
  const variant: ButtonVariant = input.variant ?? "primary";
  const focused = input.focused ?? false;
  const disabled = input.disabled ?? false;
  const palette = resolveButtonPalette(variant);

  return {
    kind: "button",
    id: input.id,
    label: input.label,
    variant,
    focused,
    disabled,
    style: {
      backgroundColor: palette.backgroundColor,
      color: disabled ? COLORS.textMuted : palette.color,
      borderColor: focused ? COLORS.focusRing : palette.borderColor,
      borderRadius: RADII.sm,
      fontFamily: TYPOGRAPHY.fontFamily,
      fontSize: TYPOGRAPHY.sizes.label,
      lineHeight: TYPOGRAPHY.lineHeights.label,
      fontWeight: TYPOGRAPHY.weights.semibold,
      paddingX: SPACING.lg,
      paddingY: SPACING.sm,
      elevation: focused ? ELEVATION.focused : ELEVATION.none,
    },
  };
}

export function createCardSpec(input: CardInput): CardSpec {
  const focused = input.focused ?? false;

  return {
    kind: "card",
    id: input.id,
    title: input.title,
    ...(input.subtitle !== undefined ? { subtitle: input.subtitle } : {}),
    focused,
    style: {
      backgroundColor: focused ? COLORS.surfaceRaised : COLORS.surface,
      borderColor: focused ? COLORS.focusRing : COLORS.borderSubtle,
      titleColor: COLORS.textPrimary,
      subtitleColor: COLORS.textSecondary,
      fontFamily: TYPOGRAPHY.fontFamily,
      titleFontSize: TYPOGRAPHY.sizes.heading,
      subtitleFontSize: TYPOGRAPHY.sizes.label,
      borderRadius: RADII.md,
      padding: SPACING.md,
      elevation: focused ? ELEVATION.focused : ELEVATION.card,
    },
  };
}

export function createRailSpec(input: RailInput): RailSpec {
  const active = input.active ?? false;
  const focusedIndex = input.focusedIndex ?? 0;
  const items = input.items.map((item, index) =>
    createCardSpec({
      ...item,
      focused: active && index === focusedIndex,
    }),
  );

  return {
    kind: "rail",
    id: input.id,
    title: input.title,
    active,
    focusedIndex,
    items,
    style: {
      gap: SPACING.md,
      paddingX: SPACING.safeX,
      paddingY: SPACING.md,
      titleColor: COLORS.textPrimary,
      fontFamily: TYPOGRAPHY.fontFamily,
      titleFontSize: TYPOGRAPHY.sizes.title,
    },
  };
}

export function createModalSpec(input: ModalInput): ModalSpec {
  const open = input.open ?? false;
  const actions = (input.actions ?? []).map((action) => createButtonSpec(action));

  return {
    kind: "modal",
    id: input.id,
    title: input.title,
    body: input.body,
    open,
    actions,
    style: {
      scrimColor: COLORS.scrim,
      backgroundColor: COLORS.surfaceRaised,
      borderColor: COLORS.border,
      titleColor: COLORS.textPrimary,
      bodyColor: COLORS.textSecondary,
      fontFamily: TYPOGRAPHY.fontFamily,
      titleFontSize: TYPOGRAPHY.sizes.title,
      bodyFontSize: TYPOGRAPHY.sizes.body,
      borderRadius: RADII.lg,
      padding: SPACING.xl,
      elevation: ELEVATION.overlay,
    },
  };
}

export function createFocusRingSpec(input: FocusRingInput = {}): FocusRingSpec {
  return {
    kind: "focus-ring",
    visible: input.visible ?? false,
    color: COLORS.focusRing,
    radius: input.radius ?? RADII.md,
    width: input.width ?? 2,
    elevation: ELEVATION.focused,
  };
}

export function createPosterSpec(input: PosterInput): PosterSpec {
  const focused = input.focused ?? false;

  return {
    kind: "poster",
    id: input.id,
    title: input.title,
    imageUrl: input.imageUrl,
    focused,
    style: {
      backgroundColor: focused ? COLORS.surfaceRaised : COLORS.surface,
      borderColor: focused ? COLORS.focusRing : COLORS.borderSubtle,
      titleColor: COLORS.textPrimary,
      fontFamily: TYPOGRAPHY.fontFamily,
      titleFontSize: TYPOGRAPHY.sizes.body,
      borderRadius: RADII.md,
      elevation: focused ? ELEVATION.focused : ELEVATION.card,
    },
  };
}

export function createTextSpec(input: TextInput): TextSpec {
  const variant: TextVariant = input.variant ?? "body";

  return {
    kind: "text",
    id: input.id,
    text: input.text,
    variant,
    style: {
      fontFamily: TYPOGRAPHY.fontFamily,
      fontSize: TYPOGRAPHY.sizes[variant],
      lineHeight: TYPOGRAPHY.lineHeights[variant],
      color: input.color ?? COLORS.textPrimary,
    },
  };
}

export function resolvePaneFocus(
  state: FocusState,
  pane: FocusPane,
  index: number,
): boolean {
  if (state.activePane !== pane) {
    return false;
  }
  return pane === "rail" ? state.railIndex === index : state.detailIndex === index;
}