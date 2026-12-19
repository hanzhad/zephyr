import type { IconName } from '../icons/index.js';

export interface TemplateHeaderAction {
  id: string;
  label: string;
  icon?: IconName;
  active?: boolean;
  accentColor?: number;
  activeTextColor?: number;
}

export interface TemplateEmptyState {
  icon?: IconName;
  title: string;
  subtitle?: string;
  ctaLabel?: string;
  ctaFocused?: boolean;
}

export interface TemplateCardRenderContext {
  index: number;
  focused: boolean;
  width: number;
  height: number;
  artWidth: number;
  artHeight: number;
}
