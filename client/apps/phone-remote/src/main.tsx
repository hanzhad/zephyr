import React from 'react';
import { createRoot } from 'react-dom/client';
import { createTransport } from '@tvos/mock-core';
import { PhoneRemoteApp } from './PhoneRemoteApp.js';
import { resolvePhoneRemoteLocation } from './utils.js';

const options = resolvePhoneRemoteLocation(window.location.search, window.location);
const transport = createTransport({
  host: options.host,
  demo: options.demo,
  initialLang: options.lang,
  latencyMs: options.latencyMs,
  locationProtocol: options.locationProtocol,
});

const baseHttpUrl = options.baseHttpUrl;

const params = new URLSearchParams(window.location.search);
const tabParam = params.get('tab');
const initialTab =
  tabParam === 'remote' || tabParam === 'watch' || tabParam === 'settings'
    ? tabParam
    : undefined;

const container = document.getElementById('root');
if (container) {
  createRoot(container).render(
    <React.StrictMode>
      <div
        style={{
          width: '100vw',
          height: '100dvh',
          background: '#F9F9FF',
          overflow: 'hidden',
          display: 'flex',
          justifyContent: 'center',
        }}
      >
        <div
          style={{
            width: '100%',
            maxWidth: 430,
            height: '100%',
            overflow: 'hidden',
          }}
        >
          <PhoneRemoteApp
            transport={transport}
            initialLocale={options.lang}
            baseHttpUrl={baseHttpUrl}
            initialTab={initialTab}
          />
        </div>
      </div>
    </React.StrictMode>
  );
}

if (
  import.meta.env.PROD &&
  typeof navigator !== 'undefined' &&
  'serviceWorker' in navigator
) {
  window.addEventListener('load', () => {
    void navigator.serviceWorker.register('./sw.js').catch(() => {});
  });
}
