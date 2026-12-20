import { describe, expect, it } from 'vitest';
import { parseTransportOptions } from '@tvos/mock-core';
import {
  buildViewHref,
  mapKeyboardEventToCommand,
  parseSimulatorView,
} from '../src/keyboard.js';

describe('Simulator parsing & keyboard mapping (node env)', () => {
  it('selects demo mode by default and WebSocket mode when ?host= is set', () => {
    const def = parseTransportOptions('');
    expect(def.demo).toBe(true);
    expect(def.host).toBeUndefined();

    const demoExplicit = parseTransportOptions('?demo=1');
    expect(demoExplicit.demo).toBe(true);

    const live = parseTransportOptions('?host=192.168.1.14:8080');
    expect(live.demo).toBe(false);
    expect(live.host).toBe('192.168.1.14:8080');
  });

  it('parses ?view= and pathname view routes (/tv, /remote, split)', () => {
    expect(parseSimulatorView('/', '?demo=1')).toBe('split');
    expect(parseSimulatorView('/tv', '?demo=1')).toBe('tv');
    expect(parseSimulatorView('/remote/', '?demo=1')).toBe('remote');
    expect(parseSimulatorView('/', '?demo=1&view=tv')).toBe('tv');
    expect(parseSimulatorView('/', '?demo=1&view=remote')).toBe('remote');
    expect(buildViewHref('?host=192.168.1.14:8080', 'tv')).toBe(
      '?host=192.168.1.14%3A8080&view=tv'
    );
    expect(buildViewHref('?demo=1&view=tv', 'split')).toBe('?demo=1');
  });

  const keyCases = [
    { input: { key: 'ArrowUp' }, expectedKey: 'UP' },
    { input: { key: 'ArrowDown' }, expectedKey: 'DOWN' },
    { input: { key: 'ArrowLeft' }, expectedKey: 'LEFT' },
    { input: { key: 'ArrowRight' }, expectedKey: 'RIGHT' },
    { input: { key: 'Enter' }, expectedKey: 'OK' },
    { input: { key: 'Escape' }, expectedKey: 'BACK' },
    { input: { key: 'Backspace' }, expectedKey: 'BACK' },
    { input: { key: ' ', code: 'Space' }, expectedKey: 'PLAY_PAUSE' },
    { input: { key: 'm' }, expectedKey: 'MUTE' },
    { input: { key: 'i' }, expectedKey: 'INFO' },
    { input: { key: 'Home' }, expectedKey: 'HOME' },
    { input: { key: 'PageUp' }, expectedKey: 'PREV' },
    { input: { key: 'PageDown' }, expectedKey: 'NEXT' },
    { input: { key: '7' }, expectedKey: '7' },
  ] as const;

  it.each(keyCases)('maps $input.key to KEY_INPUT $expectedKey', ({ input, expectedKey }) => {
    expect(mapKeyboardEventToCommand(input)).toEqual({
      type: 'KEY_INPUT',
      key: expectedKey,
      repeat: false,
    });
  });

  it('ignores editable targets and modified/prevented key events', () => {
    const inputTarget = { tagName: 'INPUT' } as unknown as EventTarget;
    const textareaTarget = { tagName: 'TEXTAREA' } as unknown as EventTarget;
    const selectTarget = { tagName: 'SELECT' } as unknown as EventTarget;
    const editableTarget = { tagName: 'DIV', isContentEditable: true } as unknown as EventTarget;

    expect(mapKeyboardEventToCommand({ key: 'ArrowRight', target: inputTarget })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: 'Enter', target: textareaTarget })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: ' ', target: selectTarget })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: 'ArrowUp', target: editableTarget })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: 'ArrowUp', ctrlKey: true })).toBeNull();
    expect(mapKeyboardEventToCommand({ key: 'ArrowUp', defaultPrevented: true })).toBeNull();
  });
});
