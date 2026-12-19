import React from 'react';
import { createRoot } from 'react-dom/client';
import { createTransport, parseTransportOptions } from '@tvos/mock-core';
import { PhoneRemoteApp } from './PhoneRemoteApp.js';

const options = parseTransportOptions(window.location.search);
const transport = createTransport({
  host: options.host,
  demo: options.demo,
  initialLang: options.lang,
  latencyMs: options.latencyMs,
});

const baseHttpUrl = options.host
  ? `${window.location.protocol === 'https:' ? 'https:' : 'http:'}//${options.host}`
  : undefined;

const container = document.getElementById('root');
if (container) {
  createRoot(container).render(
    <React.StrictMode>
      <div
        style={{
          width: '100vw',
          height: '100dvh',
          background: '#121620',
          overflow: 'hidden',
        }}
      >
        <PhoneRemoteApp
          transport={transport}
          initialLocale={options.lang}
          baseHttpUrl={baseHttpUrl}
        />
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
