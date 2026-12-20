import React, { useState } from 'react';
import {
  t,
  type ClientCommand,
  type LocaleCode,
  type OnboardingDoc,
} from '@tvos/protocol';
import {
  isGoogleApiKeyValid,
  isGoogleClientIdValid,
  isGoogleClientSecretValid,
} from '../utils.js';
import { QrCodeSvg, SvgIcon } from './SvgIcon.js';

export interface OnboardingSheetProps {
  locale: LocaleCode;
  docs: readonly OnboardingDoc[];
  onOnboardingAction: (
    cmd: Omit<Extract<ClientCommand, { type: 'ONBOARDING_ACTION' }>, 'type' | 'txId'>
  ) => void;
}

export const OnboardingSheet: React.FC<OnboardingSheetProps> = ({
  locale,
  docs,
  onOnboardingAction,
}) => {
  const [minimized, setMinimized] = useState(false);
  const [copiedCode, setCopiedCode] = useState(false);

  // Secret inputs for YouTube Key Wizard: sent only to local TV daemon via ONBOARDING_ACTION (keys_validated), cleared on submit, never logged
  const [apiKeyInput, setApiKeyInput] = useState('');
  const [clientIdInput, setClientIdInput] = useState('');
  const [clientSecretInput, setClientSecretInput] = useState('');
  const [validationMsg, setValidationMsg] = useState<string | null>(null);

  const activeDoc =
    docs.find((d) => d.state === 'active') ??
    docs.find((d) => d.state === 'done') ??
    null;

  if (!activeDoc) {
    return null;
  }

  if (minimized) {
    return (
      <button
        type="button"
        id="ob-sheet"
        className="pr-ob-pill"
        data-testid="ob-minimized-pill"
        onClick={() => setMinimized(false)}
      >
        <span>{activeDoc.kicker?.phone ?? t(locale, 'onboarding.title')}</span>
        {activeDoc.code ? <strong>{activeDoc.code}</strong> : null}
      </button>
    );
  }

  const handleCopyCode = () => {
    if (!activeDoc.code) return;
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(activeDoc.code).catch(() => {});
    }
    setCopiedCode(true);
    setTimeout(() => setCopiedCode(false), 1500);
  };

  const handleValidateKeys = (e: React.FormEvent) => {
    e.preventDefault();
    const keyOk = isGoogleApiKeyValid(apiKeyInput);
    const clientOk = isGoogleClientIdValid(clientIdInput);
    const secretOk = isGoogleClientSecretValid(clientSecretInput);

    if (!keyOk || !clientOk || !secretOk) {
      setValidationMsg(t(locale, 'errors.invalidGoogleKey'));
      return;
    }

    setValidationMsg(t(locale, 'onboarding.secretBlocked'));
    onOnboardingAction({
      service: 'youtube',
      flow: 'keys',
      action: 'keys_validated',
      checks: {
        key: keyOk,
        clientId: clientOk,
        secret: secretOk,
      },
      credentials: {
        apiKey: apiKeyInput.trim(),
        clientId: clientIdInput.trim(),
        clientSecret: clientSecretInput.trim(),
      },
    });
    // Scrub local secret inputs immediately after dispatch
    setApiKeyInput('');
    setClientIdInput('');
    setClientSecretInput('');
  };

  return (
    <div id="ob-sheet" className="pr-ob-card" data-testid="ob-sheet">
      <div className="pr-ob-card__head">
        <div>
          <div className="pr-ob-card__kicker">
            {activeDoc.kicker?.phone ?? t(locale, 'onboarding.title')}
          </div>
          <h3 className="pr-ob-card__title">{activeDoc.title.phone}</h3>
        </div>
        <button
          type="button"
          className="pr-mini-btn"
          aria-label="Minimize"
          onClick={() => setMinimized(true)}
        >
          <SvgIcon name="chevron-down" size={16} />
        </button>
      </div>

      {/* Step Chips */}
      {activeDoc.chips && activeDoc.chips[0] && (
        <div className="pr-ob-chips">
          {activeDoc.chips[0].map((chip, idx) => (
            <span
              key={`${chip.t}_${idx}`}
              className={`pr-ob-chip pr-ob-chip--${chip.s}`}
            >
              {chip.t}
            </span>
          ))}
        </div>
      )}

      {/* Steps List */}
      <ol className="pr-ob-steps">
        {activeDoc.steps.map((st, idx) => (
          <li
            key={st.id}
            className={`pr-ob-step ${idx === activeDoc.step ? 'pr-ob-step--now' : ''}`}
          >
            {st.phone}
          </li>
        ))}
      </ol>

      {/* Sign-in Code, Real Scannable QR & Link */}
      {activeDoc.flow === 'signin' && activeDoc.code && (
        <div className="pr-ob-code-box">
          {activeDoc.link && (
            <div className="pr-ob-qr-wrap">
              <QrCodeSvg value={activeDoc.link} size={132} />
            </div>
          )}
          <div className="pr-ob-code" data-testid="ob-code">
            {activeDoc.code}
          </div>
          <div className="pr-ob-code-actions">
            <button
              type="button"
              className="pr-pill-btn"
              onClick={handleCopyCode}
            >
              {copiedCode ? t(locale, 'onboarding.copied') : t(locale, 'onboarding.copyCode')}
            </button>
            {activeDoc.link && (
              <a
                className="pr-pill-btn pr-pill-btn--link"
                href={activeDoc.link}
                target="_blank"
                rel="noreferrer"
              >
                {t(locale, 'onboarding.openLink')}
              </a>
            )}
          </div>
        </div>
      )}

      {/* 4-Step YouTube Key Wizard Local Validation Form */}
      {activeDoc.flow === 'keys' && (
        <form
          className="pr-key-wizard"
          data-testid="yt-key-wizard-form"
          onSubmit={handleValidateKeys}
        >
          {activeDoc.items && (
            <div className="pr-ob-checklist">
              {activeDoc.items.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`pr-ob-check ${item.s === 'ok' ? 'pr-ob-check--ok' : ''}`}
                  onClick={() =>
                    onOnboardingAction({
                      service: 'youtube',
                      flow: 'keys',
                      action: 'tick_toggle',
                      tickId: item.id,
                    })
                  }
                >
                  <span className="pr-ob-check__indicator" aria-hidden="true">
                    {item.s === 'ok' ? (
                      <SvgIcon name="check" size={15} />
                    ) : (
                      <span className="pr-ob-radio" />
                    )}
                  </span>
                  <span>{item.label}</span>
                </button>
              ))}
            </div>
          )}

          <input
            type="password"
            className="pr-input"
            data-testid="yt-apikey-input"
            autoComplete="off"
            value={apiKeyInput}
            onChange={(e) => setApiKeyInput(e.target.value)}
            placeholder="AIza... (Google API Key)"
            aria-label="Google API Key"
          />
          <input
            type="text"
            className="pr-input"
            data-testid="yt-clientid-input"
            autoComplete="off"
            value={clientIdInput}
            onChange={(e) => setClientIdInput(e.target.value)}
            placeholder="123456-xxx.apps.googleusercontent.com"
            aria-label="OAuth Client ID"
          />
          <input
            type="password"
            className="pr-input"
            data-testid="yt-clientsecret-input"
            autoComplete="off"
            value={clientSecretInput}
            onChange={(e) => setClientSecretInput(e.target.value)}
            placeholder="GOCSPX-... (Client Secret)"
            aria-label="OAuth Client Secret"
          />

          {validationMsg && (
            <div className="pr-ob-hint" data-testid="yt-wizard-status">
              {validationMsg}
            </div>
          )}

          <button
            type="submit"
            className="pr-action-pill pr-action-pill--accent pr-action-pill--full"
            data-testid="yt-validate-keys-btn"
          >
            {t(locale, 'onboarding.validateKeys')}
          </button>
        </form>
      )}

      {activeDoc.hint?.phone && (
        <div className="pr-ob-hint">{activeDoc.hint.phone}</div>
      )}

      <div className="pr-ob-footer">
        {activeDoc.flow === 'signin' && (
          <>
            <button
              type="button"
              className="pr-pill-btn"
              onClick={() =>
                onOnboardingAction({
                  service: activeDoc.service,
                  flow: 'signin',
                  action: 'renew',
                })
              }
            >
              {t(locale, 'onboarding.renewCode')}
            </button>
            <button
              type="button"
              className="pr-pill-btn pr-pill-btn--active"
              onClick={() =>
                onOnboardingAction({
                  service: activeDoc.service,
                  flow: 'signin',
                  action: 'step_next',
                })
              }
            >
              {t(locale, 'onboarding.stepNext')}
            </button>
          </>
        )}
        <button
          type="button"
          className="pr-pill-btn pr-pill-btn--danger"
          onClick={() =>
            onOnboardingAction({
              service: activeDoc.service,
              flow: activeDoc.flow,
              action: 'cancel',
            })
          }
        >
          {t(locale, 'common.cancel')}
        </button>
      </div>
    </div>
  );
};
