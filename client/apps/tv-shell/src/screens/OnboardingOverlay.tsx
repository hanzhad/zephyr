import type { ReactElement } from 'react';
import { sanitizeOnboardingInput, t } from '@tvos/protocol';
import {
  GlassModal,
  QrPairingCard,
  SPACING,
  Stack,
  StatusPill,
  StepList,
  Text,
  type StepItem,
  type ThemeMode,
} from '@tvos/ui-kit';
import type { TvShellStore } from '../hooks/useTvShellStore.js';

export interface OnboardingOverlayProps {
  store: TvShellStore;
  theme?: ThemeMode;
}

export function OnboardingOverlay({ store, theme = 'light' }: OnboardingOverlayProps): ReactElement | null {
  const rawDoc = store.activeOnboardingDoc;
  if (!rawDoc) return null;

  const doc = sanitizeOnboardingInput(rawDoc);
  const { locale, focus, system } = store;

  const chipRow = doc.chips?.[0] ?? [];
  const qrPayload = doc.link || `http://${system.deviceIp}:8080`;

  const stepItems: readonly StepItem[] = doc.steps.map((st, idx) => {
    const done = idx < doc.step || doc.state === 'done';
    const current = !done && idx === doc.step;
    return {
      id: st.id,
      label: st.tv,
      status: done ? 'done' : current ? 'current' : 'todo',
    };
  });

  const subtitleText =
    doc.kicker?.tv ?? doc.hint?.tv ?? t(locale, 'onboarding.secretBlocked');

  return (
    <GlassModal
      title={doc.title.tv}
      subtitle={subtitleText}
      width={1120}
      primaryAction={{
        label: t(locale, 'onboarding.stepNext'),
        focused: focus.modalIndex === 0,
      }}
      secondaryActions={[
        {
          id: 'renew',
          label: t(locale, 'onboarding.renewCode'),
          variant: 'tonal',
          focused: focus.modalIndex === 1,
        },
        {
          id: 'cancel',
          label: t(locale, 'common.cancel'),
          variant: 'ghost',
          focused: focus.modalIndex === 2,
        },
      ]}
      theme={theme}
    >
      <Stack direction="column" gap={SPACING.lg}>
        {(doc.round && doc.rounds) || chipRow.length > 0 ? (
          <Stack direction="row" align="center" gap={SPACING.sm}>
            {doc.round && doc.rounds ? (
              <StatusPill
                label={`${doc.round}/${doc.rounds}`}
                tone="accent"
                mono
                theme={theme}
              />
            ) : null}
            {chipRow.map((chip, idx) => (
              <StatusPill
                key={`${chip.t}-${idx}`}
                label={chip.t}
                tone={
                  chip.s === 'done'
                    ? 'success'
                    : chip.s === 'now'
                      ? 'accent'
                      : 'neutral'
                }
                showDot={chip.s === 'done' || chip.s === 'now'}
                theme={theme}
              />
            ))}
          </Stack>
        ) : null}

        <Stack direction="row" align="center" gap={SPACING.xl}>
          {doc.flow === 'signin' ? (
            <QrPairingCard
              title={doc.title.tv}
              subtitle={doc.hint?.tv ?? t(locale, 'onboarding.secretBlocked')}
              qrValue={qrPayload}
              pairingCode={doc.code}
              urlLabel={doc.link}
              qrSize={168}
              theme={theme}
            />
          ) : null}

          <Stack direction="column" gap={SPACING.md} flexGrow={1} flexShrink={1}>
            <StepList steps={stepItems} theme={theme} />

            {doc.flow === 'keys' && doc.items ? (
              <Stack direction="row" align="center" gap={SPACING.sm}>
                {doc.items.map((item) => (
                  <StatusPill
                    key={item.id}
                    label={item.label}
                    tone={item.s === 'ok' ? 'success' : 'neutral'}
                    showDot
                    theme={theme}
                  />
                ))}
              </Stack>
            ) : null}
          </Stack>
        </Stack>

        {doc.hint?.tv && doc.kicker?.tv ? (
          <Text role="bodyMd" tone="secondary" theme={theme} maxLines={2}>
            {doc.hint.tv}
          </Text>
        ) : null}
      </Stack>
    </GlassModal>
  );
}
