import type { PreviewFrame, TouchDeltaFrame } from './types.js';

export const OPCODE_TOUCH_DELTA = 0x01;
export const OPCODE_UI_PREVIEW_JPEG = 0x02;

export const TOUCH_DELTA_BYTE_LENGTH = 6;
export const PREVIEW_HEADER_BYTE_LENGTH = 6;

export const TOUCH_FLAG_TAP = 0x01;
export const TOUCH_FLAG_PHASE_END = 0x02;
export const TOUCH_FLAG_RIGHT_CLICK = 0x04;
export const TOUCH_FLAG_SCROLL = 0x08;

export type ProtocolCodecErrorCode =
  | 'INVALID_BUFFER'
  | 'INVALID_LENGTH'
  | 'INVALID_OPCODE'
  | 'INVALID_PAYLOAD';

export class ProtocolCodecError extends Error {
  readonly code: ProtocolCodecErrorCode;

  constructor(code: ProtocolCodecErrorCode, message: string) {
    super(message);
    this.name = 'ProtocolCodecError';
    this.code = code;
    Object.setPrototypeOf(this, ProtocolCodecError.prototype);
  }
}

function toUint8Array(buf: ArrayBuffer | Uint8Array): Uint8Array {
  if (buf instanceof Uint8Array) {
    return buf;
  }
  if (buf instanceof ArrayBuffer) {
    return new Uint8Array(buf);
  }
  throw new ProtocolCodecError(
    'INVALID_BUFFER',
    'Expected ArrayBuffer or Uint8Array'
  );
}

function clampI16(value: number, field: string): number {
  if (typeof value !== 'number' || Number.isNaN(value)) {
    throw new ProtocolCodecError(
      'INVALID_PAYLOAD',
      `Invalid ${field} value: ${String(value)}`
    );
  }
  if (value >= 32767) return 32767;
  if (value <= -32768) return -32768;
  return Math.round(value);
}

export function encodeTouchDelta(frame: TouchDeltaFrame): Uint8Array {
  const out = new Uint8Array(TOUCH_DELTA_BYTE_LENGTH);
  const view = new DataView(out.buffer, out.byteOffset, out.byteLength);

  let flags = 0;
  if (frame.tap) flags |= TOUCH_FLAG_TAP;
  if (frame.phaseEnd) flags |= TOUCH_FLAG_PHASE_END;
  if (frame.rightClick) flags |= TOUCH_FLAG_RIGHT_CLICK;
  if (frame.scroll) flags |= TOUCH_FLAG_SCROLL;

  const dx = clampI16(frame.dx, 'dx');
  const dy = clampI16(frame.dy, 'dy');

  out[0] = OPCODE_TOUCH_DELTA;
  out[1] = flags;
  view.setInt16(2, dx, true);
  view.setInt16(4, dy, true);

  return out;
}

export function decodeTouchDelta(
  buf: ArrayBuffer | Uint8Array
): TouchDeltaFrame {
  const bytes = toUint8Array(buf);
  if (bytes.byteLength !== TOUCH_DELTA_BYTE_LENGTH) {
    throw new ProtocolCodecError(
      'INVALID_LENGTH',
      `TOUCH_DELTA requires exactly ${TOUCH_DELTA_BYTE_LENGTH} bytes, got ${bytes.byteLength}`
    );
  }
  if (bytes[0] !== OPCODE_TOUCH_DELTA) {
    throw new ProtocolCodecError(
      'INVALID_OPCODE',
      `Expected TOUCH_DELTA opcode 0x01, got 0x${bytes[0].toString(16).padStart(2, '0')}`
    );
  }

  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const flags = bytes[1];

  return {
    tap: (flags & TOUCH_FLAG_TAP) !== 0,
    phaseEnd: (flags & TOUCH_FLAG_PHASE_END) !== 0,
    rightClick: (flags & TOUCH_FLAG_RIGHT_CLICK) !== 0,
    scroll: (flags & TOUCH_FLAG_SCROLL) !== 0,
    dx: view.getInt16(2, true),
    dy: view.getInt16(4, true),
  };
}

export function encodePreviewFrame(frame: PreviewFrame): Uint8Array {
  if (!(frame.jpeg instanceof Uint8Array) || frame.jpeg.byteLength < 1) {
    throw new ProtocolCodecError(
      'INVALID_PAYLOAD',
      'UI_PREVIEW_JPEG requires non-empty Uint8Array jpeg payload'
    );
  }
  if (typeof frame.timestampMs !== 'number' || !Number.isFinite(frame.timestampMs)) {
    throw new ProtocolCodecError(
      'INVALID_PAYLOAD',
      `Invalid timestampMs: ${String(frame.timestampMs)}`
    );
  }

  const timestampU32 = Math.max(0, Math.min(0xffffffff, Math.round(frame.timestampMs))) >>> 0;
  const out = new Uint8Array(PREVIEW_HEADER_BYTE_LENGTH + frame.jpeg.byteLength);
  const view = new DataView(out.buffer, out.byteOffset, out.byteLength);

  out[0] = OPCODE_UI_PREVIEW_JPEG;
  out[1] = frame.drmMasked ? 1 : 0;
  view.setUint32(2, timestampU32, true);
  out.set(frame.jpeg, PREVIEW_HEADER_BYTE_LENGTH);

  return out;
}

export function decodePreviewFrame(buf: ArrayBuffer | Uint8Array): PreviewFrame {
  const bytes = toUint8Array(buf);
  if (bytes.byteLength < PREVIEW_HEADER_BYTE_LENGTH + 1) {
    throw new ProtocolCodecError(
      'INVALID_LENGTH',
      `UI_PREVIEW_JPEG requires at least ${PREVIEW_HEADER_BYTE_LENGTH + 1} bytes, got ${bytes.byteLength}`
    );
  }
  if (bytes[0] !== OPCODE_UI_PREVIEW_JPEG) {
    throw new ProtocolCodecError(
      'INVALID_OPCODE',
      `Expected UI_PREVIEW_JPEG opcode 0x02, got 0x${bytes[0].toString(16).padStart(2, '0')}`
    );
  }

  const drmByte = bytes[1];
  if (drmByte > 1) {
    throw new ProtocolCodecError(
      'INVALID_PAYLOAD',
      `Invalid drmMasked flag ${drmByte}; expected 0 or 1`
    );
  }

  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const timestampMs = view.getUint32(2, true);
  const jpeg = bytes.slice(PREVIEW_HEADER_BYTE_LENGTH);

  return {
    drmMasked: drmByte === 1,
    timestampMs,
    jpeg,
  };
}
