import type { ReactElement } from 'react';
import type { TvOsHostBridge } from '@tvos/protocol';
import { mountTvApp, type MountedTvApp } from './reconciler.js';

declare global {
  // eslint-disable-next-line no-var
  var __TVOS_HOST__: TvOsHostBridge | undefined;
}

export function getQuickJsHostBridge(): TvOsHostBridge {
  const host = (globalThis as { __TVOS_HOST__?: unknown }).__TVOS_HOST__;
  if (!host || typeof host !== 'object') {
    throw new Error(
      'QuickJS host bridge globalThis.__TVOS_HOST__ is missing. Ensure the tvOS native runtime injects __TVOS_HOST__ before evaluating tv-shell.js.'
    );
  }
  const candidate = host as Partial<TvOsHostBridge>;
  if (
    typeof candidate.flushOps !== 'function' ||
    typeof candidate.sendCommand !== 'function' ||
    typeof candidate.onEvent !== 'function'
  ) {
    throw new Error(
      'QuickJS host bridge globalThis.__TVOS_HOST__ is invalid: expected flushOps, sendCommand, and onEvent functions.'
    );
  }
  return candidate as TvOsHostBridge;
}

export function mountQuickJsTvApp(element: ReactElement): MountedTvApp {
  return mountTvApp(element, getQuickJsHostBridge());
}

export {
  View,
  Text,
  Image,
  type ViewProps,
  type TextProps,
  type ImageProps
} from './primitives.js';

export {
  tvReconciler,
  createTvReconciler,
  mountTvApp,
  type MountedTvApp
} from './reconciler.js';

export type {
  ViewStyle,
  TextStyle,
  SceneOp,
  TvOsHostBridge,
  TvOsHostEvent,
  ClientCommand,
  CoreEvent,
  NavigationKey
} from '@tvos/protocol';
