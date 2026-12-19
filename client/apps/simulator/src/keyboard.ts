import type { ClientCommand, NavigationKey } from '@tvos/protocol';

export type SimulatorViewMode = 'split' | 'tv' | 'remote';

export interface KeyboardEventLike {
  key: string;
  code?: string;
  repeat?: boolean;
  defaultPrevented?: boolean;
  metaKey?: boolean;
  ctrlKey?: boolean;
  altKey?: boolean;
  shiftKey?: boolean;
  target?: EventTarget | null;
}

export function isEditableEventTarget(target: EventTarget | null | undefined): boolean {
  if (!target || typeof target !== 'object') {
    return false;
  }
  const el = target as {
    tagName?: string;
    isContentEditable?: boolean;
  };
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') {
    return true;
  }
  return Boolean(el.isContentEditable);
}

export function mapKeyboardEventToKey(e: KeyboardEventLike): NavigationKey | string | null {
  if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) {
    return null;
  }
  if (isEditableEventTarget(e.target)) {
    return null;
  }

  const key = e.key;
  const code = e.code ?? '';

  if (key === 'ArrowUp') return 'UP';
  if (key === 'ArrowDown') return 'DOWN';
  if (key === 'ArrowLeft') return 'LEFT';
  if (key === 'ArrowRight') return 'RIGHT';
  if (key === 'Enter') return 'OK';
  if (key === 'Escape' || key === 'Backspace') return 'BACK';
  if (key === ' ' || key === 'Spacebar' || code === 'Space') return 'PLAY_PAUSE';
  if (key === 'Home') return 'HOME';
  if (key === 'PageUp') return 'PREV';
  if (key === 'PageDown') return 'NEXT';
  if (key === 'ContextMenu' || key === 'Menu' || code === 'ContextMenu') return 'MENU';

  const lower = key.toLowerCase();
  if (lower === 'm' || code === 'KeyM') return 'MUTE';
  if (lower === 'i' || code === 'KeyI') return 'INFO';
  if (lower === 'u' || code === 'KeyU') return 'MENU';

  if (/^[0-9]$/.test(key)) {
    return key;
  }

  return null;
}

export function mapKeyboardEventToCommand(
  e: KeyboardEventLike
): Extract<ClientCommand, { type: 'KEY_INPUT' }> | null {
  const mapped = mapKeyboardEventToKey(e);
  if (!mapped) {
    return null;
  }
  return {
    type: 'KEY_INPUT',
    key: mapped as NavigationKey,
    repeat: Boolean(e.repeat),
  };
}

export function parseSimulatorView(pathname: string, search: string): SimulatorViewMode {
  const query = search.startsWith('?') ? search.slice(1) : search;
  const params = new URLSearchParams(query);
  const rawView = params.get('view')?.trim().toLowerCase();

  if (rawView === 'tv') return 'tv';
  if (rawView === 'remote') return 'remote';
  if (rawView === 'split') return 'split';

  const cleanPath = pathname.replace(/\/+$/, '').toLowerCase();
  if (cleanPath.endsWith('/tv')) return 'tv';
  if (cleanPath.endsWith('/remote')) return 'remote';

  return 'split';
}

export function buildViewHref(
  search: string,
  targetView: SimulatorViewMode
): string {
  const query = search.startsWith('?') ? search.slice(1) : search;
  const params = new URLSearchParams(query);
  if (targetView === 'split') {
    params.delete('view');
  } else {
    params.set('view', targetView);
  }
  const qs = params.toString();
  return qs ? `?${qs}` : '?demo=1';
}
