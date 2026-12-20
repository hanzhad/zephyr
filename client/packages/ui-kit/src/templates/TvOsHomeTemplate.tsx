import type { ReactElement, ReactNode } from 'react';
import {
  AMBIENT_BACKDROP_DARK_URI,
  AMBIENT_BACKDROP_LIGHT_URI,
  RADII,
  SAFE_MARGIN,
  SPACING,
  TV_HEIGHT,
  TV_WIDTH,
  type ThemeMode,
} from '../tokens.js';
import type { IconName } from '../icons/index.js';
import {
  BaseButton,
  Box,
  ImageBox,
  Stack,
  Text,
} from '../atoms/index.js';
import {
  AppDock,
  GlassToast,
  KeycapHint,
  QrPairingCard,
  StatusPill,
  type AppDockItem,
  type GlassToastTone,
} from '../composites/index.js';

export interface HomeResumePill {
  id: string;
  label: string;
  focused?: boolean;
}

export interface TvOsHomeTemplateProps {
  title?: string;
  clockLabel: string;
  networkIcon?: IconName;
  networkLabel?: string;
  backdropUri?: string;
  apps: readonly AppDockItem[];
  focusedAppIndex?: number;
  resumePills?: readonly HomeResumePill[];
  idleDimmed?: boolean;
  pairingCard?: {
    title: string;
    subtitle: string;
    qrValue: string;
    pairingCode?: string;
    urlLabel?: string;
  };
  keycapHints?: readonly { keyLabel: string; actionLabel: string; icon?: IconName }[];
  toast?: { message: string; tone?: GlassToastTone; icon?: IconName } | null;
  miniPlayerSlot?: ReactNode;
  theme?: ThemeMode;
}

/**
 * Zone A1 Zero-Sidebar Zephyr OS Home Launcher Template.
 * Full-bleed atmospheric backdrop + top status pills + centered spatial AppDock + optional idle QR pairing card.
 */
export function TvOsHomeTemplate({
  title,
  clockLabel,
  networkIcon = 'wifi',
  networkLabel,
  backdropUri,
  apps,
  focusedAppIndex = 0,
  resumePills,
  idleDimmed = false,
  pairingCard,
  keycapHints,
  toast,
  miniPlayerSlot,
  theme = 'light',
}: TvOsHomeTemplateProps): ReactElement {
  const defaultBackdrop =
    theme === 'dark' ? AMBIENT_BACKDROP_DARK_URI : AMBIENT_BACKDROP_LIGHT_URI;

  return (
    <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
      <Box position="absolute" top={0} left={0} width={TV_WIDTH} height={TV_HEIGHT}>
        <ImageBox
          src={backdropUri ?? defaultBackdrop}
          width={TV_WIDTH}
          height={TV_HEIGHT}
          radius={0}
          resizeMode="cover"
          theme={theme}
        />
      </Box>

      <Box
        width={TV_WIDTH}
        height={TV_HEIGHT}
        padding={SAFE_MARGIN}
        flexDirection="column"
        justifyContent="space-between"
        opacity={idleDimmed ? 0.55 : 1.0}
      >
        {/* Top bar */}
        <Stack direction="row" align="center" justify="space-between">
          {title ? (
            <Text role="headlineMd" tone="primary" theme={theme} maxLines={1}>
              {title}
            </Text>
          ) : (
            <Box width={1} height={1} />
          )}

          <Stack direction="row" align="center" gap={SPACING.sm}>
            {networkLabel ? (
              <StatusPill label={networkLabel} icon={networkIcon} theme={theme} />
            ) : null}
            <StatusPill label={clockLabel} mono theme={theme} />
          </Stack>
        </Stack>

        {/* Center Spatial App Dock + Optional Quick Resume */}
        <Stack direction="column" align="center" gap={SPACING.lg}>
          {resumePills && resumePills.length > 0 && !idleDimmed ? (
            <Stack direction="row" align="center" justify="center" gap={SPACING.sm}>
              {resumePills.slice(0, 2).map((pill) => (
                <BaseButton
                  key={pill.id}
                  label={pill.label}
                  variant="tonal"
                  focused={pill.focused}
                  theme={theme}
                  height={40}
                  radius={RADII.full}
                />
              ))}
            </Stack>
          ) : null}

          <AppDock
            items={apps}
            focusedIndex={idleDimmed ? -1 : focusedAppIndex}
            showLabelOnlyOnFocus
            theme={theme}
          />
        </Stack>

        {/* Bottom row: Keycap hints + Idle QR Pairing Card */}
        <Stack direction="row" align="flex-end" justify="space-between">
          <Stack direction="row" align="center" gap={SPACING.sm}>
            {keycapHints?.map((hint) => (
              <KeycapHint
                key={`${hint.keyLabel}-${hint.actionLabel}`}
                keyLabel={hint.keyLabel}
                actionLabel={hint.actionLabel}
                icon={hint.icon}
                theme={theme}
              />
            ))}
          </Stack>

          {pairingCard && idleDimmed ? (
            <QrPairingCard
              title={pairingCard.title}
              subtitle={pairingCard.subtitle}
              qrValue={pairingCard.qrValue}
              pairingCode={pairingCard.pairingCode}
              urlLabel={pairingCard.urlLabel}
              theme={theme}
            />
          ) : (
            <Box width={1} height={1} />
          )}
        </Stack>
      </Box>

      {toast ? (
        <Box position="absolute" top={SAFE_MARGIN} right={SAFE_MARGIN}>
          <GlassToast
            message={toast.message}
            tone={toast.tone}
            icon={toast.icon}
            theme={theme}
          />
        </Box>
      ) : null}

      {miniPlayerSlot}
    </Box>
  );
}
