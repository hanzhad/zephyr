import React, { useMemo, useState } from 'react';
import {
  t,
  type AbrCap,
  type AudioOutput,
  type ClientCommand,
  type LocaleCode,
  type OnboardingDoc,
  type SystemStateSnapshot,
} from '@tvos/protocol';
import {
  LANGUAGE_CATALOG,
  resolveLanguageOption,
  type LanguageOption,
} from '@tvos/ui-kit/tokens';
import type { EpgStoreStats } from '../epg-store.js';
import { OnboardingSheet } from './OnboardingSheet.js';
import { BrandMarkSvg, SvgIcon } from './SvgIcon.js';

export interface SettingsTabProps {
  locale: LocaleCode;
  selectedLanguageId?: string;
  system: SystemStateSnapshot;
  onboardingDocs: readonly OnboardingDoc[];
  epgStats: EpgStoreStats;
  onCecControl: (action: 'standby' | 'wake') => void;
  onSetSystemPref: (prefs: {
    lang?: LocaleCode;
    audioOut?: AudioOutput;
    qualityCap?: AbrCap;
  }) => void;
  onSelectLanguage?: (option: LanguageOption) => void;
  onOnboardingAction: (
    cmd: Omit<Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }>, 'type' | 'txId'>
  ) => void;
  onInjectFault: (
    cmd: Omit<Extract<ClientCommand, { type: 'INJECT_MOCK_FAULT' }>, 'type'>
  ) => void;
  onClearEpg: () => void;
}

export const SettingsTab: React.FC<SettingsTabProps> = ({
  locale,
  selectedLanguageId,
  system,
  onboardingDocs,
  epgStats,
  onCecControl,
  onSetSystemPref,
  onSelectLanguage,
  onOnboardingAction,
  onInjectFault,
  onClearEpg,
}) => {
  const [latencyMs, setLatencyMs] = useState<number>(60);
  const [langPickerOpen, setLangPickerOpen] = useState<boolean>(false);
  const [langSearch, setLangSearch] = useState<string>('');

  const activeLanguage = useMemo(
    () => resolveLanguageOption(selectedLanguageId ?? locale),
    [selectedLanguageId, locale]
  );

  const filteredLanguages = useMemo(() => {
    const q = langSearch.trim().toLowerCase();
    if (!q) return LANGUAGE_CATALOG;
    return LANGUAGE_CATALOG.filter(
      (opt) =>
        opt.nativeName.toLowerCase().includes(q) ||
        opt.englishName.toLowerCase().includes(q) ||
        opt.id.toLowerCase().includes(q)
    );
  }, [langSearch]);

  const handleChooseLanguage = (option: LanguageOption) => {
    if (onSelectLanguage) {
      onSelectLanguage(option);
    } else {
      onSetSystemPref({ lang: option.coreLocale });
    }
    setLangPickerOpen(false);
  };

  const cecDotClass =
    system.cecState === 'on'
      ? 'pr-status-dot--green'
      : system.cecState === 'standby'
        ? 'pr-status-dot--amber'
        : 'pr-status-dot--muted';

  return (
    <div className="pr-tab-page pr-settings-page" data-testid="settings-tab">
      {/* Group 1: Connected Accounts & Onboarding (iOS/M3 flat grouped rows) */}
      <section className="pr-settings-section">
        <div className="pr-settings-section__label">{t(locale, 'onboarding.title')}</div>
        <div className="pr-settings-group">
          <div className="pr-settings-row" data-testid="status-card-sweettv">
            <div className="pr-settings-row__icon">
              <BrandMarkSvg name="live-tv" size={24} />
            </div>
            <div className="pr-settings-row__body">
              <div className="pr-settings-row__title">{t(locale, 'sweettv.title')}</div>
              <div className="pr-settings-row__sub">
                <span
                  className={`pr-status-dot ${
                    system.sweettvSignedIn ? 'pr-status-dot--green' : 'pr-status-dot--muted'
                  }`}
                />
                <span>
                  {system.sweettvSignedIn
                    ? t(locale, 'common.signedIn')
                    : t(locale, 'onboarding.signInSweetTv')}
                </span>
              </div>
            </div>
            <button
              type="button"
              className="pr-settings-row__drill"
              data-testid="start-sweettv-signin-btn"
              onClick={() =>
                onOnboardingAction({
                  service: 'sweettv',
                  flow: 'signin',
                  action: 'start',
                })
              }
            >
              <span>
                {system.sweettvSignedIn ? t(locale, 'common.open') : t(locale, 'common.signIn')}
              </span>
              <SvgIcon name="chevron-right" size={15} />
            </button>
          </div>

          <div className="pr-settings-row" data-testid="status-card-youtube">
            <div className="pr-settings-row__icon">
              <BrandMarkSvg name="video-stream" size={24} />
            </div>
            <div className="pr-settings-row__body">
              <div className="pr-settings-row__title">{t(locale, 'youtube.title')}</div>
              <div className="pr-settings-row__sub">
                <span
                  className={`pr-status-dot ${
                    system.ytSignedIn ? 'pr-status-dot--green' : 'pr-status-dot--muted'
                  }`}
                />
                <span>
                  {system.ytSignedIn
                    ? t(locale, 'common.signedIn')
                    : t(locale, 'onboarding.signInYouTube')}
                </span>
              </div>
            </div>
            <button
              type="button"
              className="pr-settings-row__drill"
              data-testid="start-yt-signin-btn"
              onClick={() =>
                onOnboardingAction({
                  service: 'youtube',
                  flow: 'signin',
                  action: 'start',
                })
              }
            >
              <span>
                {system.ytSignedIn ? t(locale, 'common.open') : t(locale, 'common.signIn')}
              </span>
              <SvgIcon name="chevron-right" size={15} />
            </button>
          </div>

          <div className="pr-settings-row" data-testid="status-card-yt-keys">
            <div className="pr-settings-row__icon pr-settings-row__icon--tint">
              <SvgIcon name="accounts" size={18} />
            </div>
            <div className="pr-settings-row__body">
              <div className="pr-settings-row__title">{t(locale, 'onboarding.ytKeysWizard')}</div>
              <div className="pr-settings-row__sub">
                <span
                  className={`pr-status-dot ${
                    system.ytKeysConfigured ? 'pr-status-dot--green' : 'pr-status-dot--amber'
                  }`}
                />
                <span>
                  {system.ytKeysConfigured
                    ? t(locale, 'onboarding.statusDone')
                    : t(locale, 'onboarding.ytKeysDesc')}
                </span>
              </div>
            </div>
            <button
              type="button"
              className="pr-settings-row__drill"
              data-testid="start-yt-keys-btn"
              onClick={() =>
                onOnboardingAction({
                  service: 'youtube',
                  flow: 'keys',
                  action: 'start',
                })
              }
            >
              <span>{t(locale, 'common.open')}</span>
              <SvgIcon name="chevron-right" size={15} />
            </button>
          </div>
        </div>

        <OnboardingSheet
          locale={locale}
          docs={onboardingDocs}
          onOnboardingAction={onOnboardingAction}
        />
      </section>

      {/* Group 2: Display, Audio & Language */}
      <section className="pr-settings-section">
        <div className="pr-settings-section__label">{t(locale, 'settings.language')}</div>
        <div className="pr-settings-group" data-testid="language-selector">
          <button
            type="button"
            className="pr-settings-row pr-settings-row--btn"
            data-testid="language-selector-trigger"
            aria-expanded={langPickerOpen}
            onClick={() => {
              setLangPickerOpen((prev) => {
                const next = !prev;
                if (next) setLangSearch('');
                return next;
              });
            }}
          >
            <div className="pr-settings-row__icon pr-settings-row__icon--tint">
              <SvgIcon name="language" size={18} />
            </div>
            <div className="pr-settings-row__body">
              <div className="pr-settings-row__title">{activeLanguage.nativeName}</div>
              <div className="pr-settings-row__sub">
                <span>{activeLanguage.englishName}</span>
                <span className="pr-muted-badge" data-testid="language-count-badge">
                  · {LANGUAGE_CATALOG.length}
                </span>
              </div>
            </div>
            <div className="pr-settings-row__value">
              <span className="pr-lang-code">{activeLanguage.id.toUpperCase()}</span>
              <SvgIcon name={langPickerOpen ? 'chevron-up' : 'chevron-down'} size={16} />
            </div>
          </button>

          {langPickerOpen && (
            <div className="pr-lang-drawer" data-testid="language-picker-drawer">
              <div className="pr-search-field">
                <SvgIcon name="search" size={15} className="pr-search-field__icon" />
                <input
                  type="search"
                  className="pr-input pr-input--with-icon"
                  data-testid="language-search-input"
                  value={langSearch}
                  onChange={(e) => setLangSearch(e.target.value)}
                  placeholder={t(locale, 'common.search')}
                  aria-label={t(locale, 'common.search')}
                />
              </div>
              <div className="pr-lang-list" data-testid="language-picker-list">
                {filteredLanguages.map((opt) => {
                  const isSelected = opt.id === activeLanguage.id;
                  return (
                    <button
                      key={opt.id}
                      type="button"
                      data-testid={`lang-btn-${opt.id}`}
                      className={`pr-lang-option ${isSelected ? 'pr-lang-option--active' : ''}`}
                      onClick={() => handleChooseLanguage(opt)}
                    >
                      <div className="pr-lang-option__text">
                        <span className="pr-lang-option__native">{opt.nativeName}</span>
                        <span className="pr-lang-option__english">{opt.englishName}</span>
                      </div>
                      {isSelected && <SvgIcon name="check" size={16} />}
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* Audio Output Row */}
          <div className="pr-settings-row pr-settings-row--stacked">
            <div className="pr-settings-row__head">
              <div className="pr-settings-row__icon pr-settings-row__icon--tint">
                <SvgIcon name="volume-up" size={18} />
              </div>
              <div className="pr-settings-row__title">{t(locale, 'settings.audioOutput')}</div>
            </div>
            <div className="pr-seg-row">
              <button
                type="button"
                data-testid="audio-hdmi-btn"
                className={`pr-seg-btn ${system.audioOut === 'hdmi' ? 'pr-seg-btn--active' : ''}`}
                onClick={() => onSetSystemPref({ audioOut: 'hdmi' })}
              >
                {t(locale, 'settings.audioHdmi')}
              </button>
              <button
                type="button"
                data-testid="audio-headphones-btn"
                className={`pr-seg-btn ${
                  system.audioOut === 'headphones' ? 'pr-seg-btn--active' : ''
                }`}
                onClick={() => onSetSystemPref({ audioOut: 'headphones' })}
              >
                {t(locale, 'settings.audioHeadphones')}
              </button>
            </div>
          </div>

          {/* Quality Cap Row */}
          <div className="pr-settings-row pr-settings-row--stacked">
            <div className="pr-settings-row__head">
              <div className="pr-settings-row__icon pr-settings-row__icon--tint">
                <SvgIcon name="tv" size={18} />
              </div>
              <div className="pr-settings-row__title">{t(locale, 'settings.qualityCap')}</div>
            </div>
            <div className="pr-seg-row">
              {(
                [
                  { id: '720p', key: 'settings.quality720' },
                  { id: '1080p', key: 'settings.quality1080' },
                  { id: 'unlimited', key: 'settings.qualityUnlimited' },
                ] as const
              ).map((q) => (
                <button
                  key={q.id}
                  type="button"
                  data-testid={`quality-btn-${q.id}`}
                  className={`pr-seg-btn ${
                    system.qualityCap === q.id ? 'pr-seg-btn--active' : ''
                  }`}
                  onClick={() => onSetSystemPref({ qualityCap: q.id })}
                >
                  {t(locale, q.key)}
                </button>
              ))}
            </div>
          </div>
        </div>
      </section>

      {/* Group 3: HDMI-CEC Power */}
      <section className="pr-settings-section">
        <div className="pr-settings-section__label">{t(locale, 'cec.title')}</div>
        <div className="pr-settings-group">
          <div className="pr-settings-row pr-settings-row--stacked">
            <div className="pr-settings-row__head pr-settings-row__head--between">
              <div className="pr-settings-row__head">
                <div className="pr-settings-row__icon pr-settings-row__icon--tint">
                  <SvgIcon name="power" size={18} />
                </div>
                <div className="pr-settings-row__title">{t(locale, 'cec.title')}</div>
              </div>
              <span className="pr-settings-row__value" data-testid="cec-state-badge">
                <span className={`pr-status-dot ${cecDotClass}`} />
                <span>
                  {system.cecState === 'on'
                    ? t(locale, 'cec.stateOn')
                    : system.cecState === 'standby'
                      ? t(locale, 'cec.stateStandby')
                      : t(locale, 'cec.stateUnknown')}
                </span>
              </span>
            </div>
            <div className="pr-grid-2">
              <button
                type="button"
                className="pr-pill-btn"
                data-testid="cec-wake-btn"
                onClick={() => onCecControl('wake')}
              >
                {t(locale, 'cec.wake')}
              </button>
              <button
                type="button"
                className="pr-pill-btn"
                data-testid="cec-standby-btn"
                onClick={() => onCecControl('standby')}
              >
                {t(locale, 'cec.standby')}
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* Group 4: Local EPG Index & Diagnostics */}
      <section className="pr-settings-section">
        <div className="pr-settings-section__label">{t(locale, 'settings.epgIndex')}</div>
        <div className="pr-settings-group">
          <div className="pr-settings-row">
            <div className="pr-settings-row__icon pr-settings-row__icon--tint">
              <SvgIcon name="guide" size={18} />
            </div>
            <div className="pr-settings-row__body">
              <div className="pr-settings-row__title">{t(locale, 'settings.epgIndex')}</div>
              <div className="pr-settings-row__sub" data-testid="epg-index-stats">
                {t(locale, 'settings.epgIndexStats', {
                  channels: epgStats.channelCount,
                  programs: epgStats.programCount,
                })}
                {epgStats.lastSearchMs !== null ? ` · ${epgStats.lastSearchMs} ms` : ''}
              </div>
            </div>
            <button
              type="button"
              className="pr-settings-row__drill pr-settings-row__drill--danger"
              onClick={onClearEpg}
            >
              {t(locale, 'common.clear')}
            </button>
          </div>

          <div className="pr-settings-row pr-settings-row--stacked">
            <div className="pr-settings-row__head">
              <div className="pr-settings-row__icon pr-settings-row__icon--tint">
                <SvgIcon name="settings" size={18} />
              </div>
              <div className="pr-settings-row__title">{t(locale, 'settings.faultInjector')}</div>
            </div>
            <div className="pr-grid-2">
              <button
                type="button"
                className="pr-pill-btn pr-pill-btn--danger"
                data-testid="inject-next-error-btn"
                onClick={() =>
                  onInjectFault({
                    fault: 'next_command_error',
                    code: 'STREAM_UNAVAILABLE',
                  })
                }
              >
                {t(locale, 'settings.simulateError')}
              </button>
              <button
                type="button"
                className="pr-pill-btn"
                onClick={() => onInjectFault({ fault: 'clear' })}
              >
                {t(locale, 'common.clear')}
              </button>
            </div>
            <div className="pr-seg-row">
              {[0, 150, 500].map((ms) => (
                <button
                  key={ms}
                  type="button"
                  className={`pr-seg-btn ${latencyMs === ms ? 'pr-seg-btn--active' : ''}`}
                  onClick={() => {
                    setLatencyMs(ms);
                    onInjectFault({ fault: 'latency_ms', latencyMs: ms });
                  }}
                >
                  {ms} ms
                </button>
              ))}
            </div>
          </div>
        </div>
      </section>
    </div>
  );
};
