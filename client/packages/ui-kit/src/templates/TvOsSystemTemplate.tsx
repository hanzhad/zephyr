import type { ReactElement, ReactNode } from 'react';
import {
  SAFE_MARGIN,
  TV_HEIGHT,
  TV_WIDTH,
  type ThemeMode,
} from '../tokens.js';
import type { IconName } from '../icons/index.js';
import { Box } from '../atoms/index.js';
import {
  GlassModal,
  GlassToast,
  SettingsList,
  type GlassToastTone,
  type ModalAction,
  type SettingsCategoryItem,
} from '../composites/index.js';

export interface TvOsSystemTemplateProps {
  mode: 'modal' | 'settings';
  title: string;
  subtitle: string;
  closeFocused?: boolean;
  /** Used when mode === 'modal' */
  primaryAction?: {
    label: string;
    icon?: IconName;
    focused?: boolean;
    disabled?: boolean;
  };
  secondaryActions?: readonly ModalAction[];
  modalWidth?: number;
  modalAlign?: 'center' | 'right' | 'left';
  /** Used when mode === 'settings' */
  categories?: readonly SettingsCategoryItem[];
  activeCategoryId?: string;
  focusedCategoryIndex?: number;
  categoryFocusActive?: boolean;
  toast?: { message: string; tone?: GlassToastTone; icon?: IconName } | null;
  theme?: ThemeMode;
  children?: ReactNode;
}

/**
 * Zone A1 Zero-Sidebar System Overlay Template (Settings, Accounts, CEC, QR Pairing, Quick Menu).
 * Always enforces title, subtitle, and × close cue via GlassModal or SettingsList.
 */
export function TvOsSystemTemplate({
  mode,
  title,
  subtitle,
  closeFocused = false,
  primaryAction,
  secondaryActions,
  modalWidth = 820,
  modalAlign = 'center',
  categories = [],
  activeCategoryId = '',
  focusedCategoryIndex = -1,
  categoryFocusActive = true,
  toast,
  theme = 'light',
  children,
}: TvOsSystemTemplateProps): ReactElement {
  return (
    <Box width={TV_WIDTH} height={TV_HEIGHT} overflow="hidden">
      {mode === 'settings' ? (
        <SettingsList
          title={title}
          subtitle={subtitle}
          categories={categories}
          activeCategoryId={activeCategoryId}
          focusedCategoryIndex={focusedCategoryIndex}
          categoryFocusActive={categoryFocusActive}
          closeFocused={closeFocused}
          theme={theme}
        >
          {children}
        </SettingsList>
      ) : (
        <GlassModal
          title={title}
          subtitle={subtitle}
          primaryAction={primaryAction}
          secondaryActions={secondaryActions}
          closeFocused={closeFocused}
          width={modalWidth}
          align={modalAlign}
          theme={theme}
        >
          {children}
        </GlassModal>
      )}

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
    </Box>
  );
}
