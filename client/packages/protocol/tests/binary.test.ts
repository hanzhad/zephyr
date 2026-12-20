import { describe, expect, it } from 'vitest';
import {
  OPCODE_TOUCH_DELTA,
  OPCODE_UI_PREVIEW_JPEG,
  ProtocolCodecError,
  decodePreviewFrame,
  decodeTouchDelta,
  encodePreviewFrame,
  encodeTouchDelta,
  type ProtocolCodecErrorCode,
} from '../src/binary.js';

function expectCodecError(fn: () => unknown, expectedCode: ProtocolCodecErrorCode): void {
  let caught: unknown;
  try {
    fn();
  } catch (err) {
    caught = err;
  }
  expect(caught).toBeInstanceOf(ProtocolCodecError);
  expect((caught as ProtocolCodecError).code).toBe(expectedCode);
}

describe('binary codecs BVA & Rust tvos-protocol golden vectors', () => {
  describe('0x01 TOUCH_DELTA', () => {
    // Exact byte-for-byte parity with `core/crates/tvos-protocol/src/binary.rs`
    const GOLDEN_TOUCH_VECTORS = [
      {
        id: 'all flags + negative dx (-1234) + positive dy (4567)',
        frame: { tap: true, phaseEnd: true, rightClick: true, scroll: true, dx: -1234, dy: 4567 },
        hex: [0x01, 0x0f, 0x2e, 0xfb, 0xd7, 0x11],
      },
      {
        id: 'no flags + i16::MIN (-32768) + i16::MAX (32767)',
        frame: { tap: false, phaseEnd: false, rightClick: false, scroll: false, dx: -32768, dy: 32767 },
        hex: [0x01, 0x00, 0x00, 0x80, 0xff, 0x7f],
      },
      {
        id: 'zero delta + tap only',
        frame: { tap: true, phaseEnd: false, rightClick: false, scroll: false, dx: 0, dy: 0 },
        hex: [0x01, 0x01, 0x00, 0x00, 0x00, 0x00],
      },
      {
        id: 'phaseEnd + scroll + (-1, 1)',
        frame: { tap: false, phaseEnd: true, rightClick: false, scroll: true, dx: -1, dy: 1 },
        hex: [0x01, 0x0a, 0xff, 0xff, 0x01, 0x00],
      },
    ] as const;

    it.each(GOLDEN_TOUCH_VECTORS)(
      'matches Rust golden bytes for $id',
      ({ frame, hex }) => {
        const encoded = encodeTouchDelta(frame);
        expect(encoded).toBeInstanceOf(Uint8Array);
        expect(Array.from(encoded)).toEqual([...hex]);
        expect(decodeTouchDelta(new Uint8Array(hex))).toEqual(frame);
      }
    );

    const CLAMP_AND_ROUND_CASES = [
      { id: 'underflow L-1 (-32769)', dx: -32769, dy: -32769, wantDx: -32768, wantDy: -32768 },
      { id: 'exact min L (-32768)', dx: -32768, dy: -32768, wantDx: -32768, wantDy: -32768 },
      { id: 'min+1 (-32767)', dx: -32767, dy: -32767, wantDx: -32767, wantDy: -32767 },
      { id: 'zero (0)', dx: 0, dy: -0, wantDx: 0, wantDy: 0 },
      { id: 'max-1 (32766)', dx: 32766, dy: 32766, wantDx: 32766, wantDy: 32766 },
      { id: 'exact max L (32767)', dx: 32767, dy: 32767, wantDx: 32767, wantDy: 32767 },
      { id: 'overflow L+1 (32768)', dx: 32768, dy: 32768, wantDx: 32767, wantDy: 32767 },
      { id: 'extreme +/-99999', dx: 99999, dy: -99999, wantDx: 32767, wantDy: -32768 },
      { id: '+Infinity / -Infinity', dx: Number.POSITIVE_INFINITY, dy: Number.NEGATIVE_INFINITY, wantDx: 32767, wantDy: -32768 },
      { id: 'float rounding (1.9 / -1.9)', dx: 1.9, dy: -1.9, wantDx: 2, wantDy: -2 },
      { id: 'float rounding (1.4 / -1.4)', dx: 1.4, dy: -1.4, wantDx: 1, wantDy: -1 },
      { id: 'float rounding (0.4 / -0.4)', dx: 0.4, dy: -0.4, wantDx: 0, wantDy: 0 },
    ] as const;

    it.each(CLAMP_AND_ROUND_CASES)(
      'clamps and rounds dx/dy at boundary: $id',
      ({ dx, dy, wantDx, wantDy }) => {
        const encoded = encodeTouchDelta({
          tap: false,
          phaseEnd: false,
          rightClick: false,
          scroll: false,
          dx,
          dy,
        });
        expect(encoded.byteLength).toBe(6);
        expect(decodeTouchDelta(encoded)).toEqual({
          tap: false,
          phaseEnd: false,
          rightClick: false,
          scroll: false,
          dx: wantDx,
          dy: wantDy,
        });
      }
    );

    it('round-trips all 16 flag bitmask combinations with exact i16 bounds [-32768, 32767]', () => {
      for (let mask = 0; mask < 16; mask += 1) {
        const frame = {
          tap: (mask & 0x01) !== 0,
          phaseEnd: (mask & 0x02) !== 0,
          rightClick: (mask & 0x04) !== 0,
          scroll: (mask & 0x08) !== 0,
          dx: -32768,
          dy: 32767,
        };
        const encoded = encodeTouchDelta(frame);
        expect(encoded[0]).toBe(OPCODE_TOUCH_DELTA);
        expect(encoded[1]).toBe(mask);
        expect(decodeTouchDelta(encoded)).toEqual(frame);
      }
    });

    it('ignores upper reserved flag bits (0xF0) on decode to match Rust bitmasking', () => {
      const decoded = decodeTouchDelta(new Uint8Array([0x01, 0xf5, 0x01, 0x00, 0xfe, 0xff]));
      expect(decoded).toEqual({
        tap: true,
        phaseEnd: false,
        rightClick: true,
        scroll: false,
        dx: 1,
        dy: -2,
      });
    });

    it('handles multi-frame contiguous backing buffers via ArrayBuffer and subarray views', () => {
      const f1 = encodeTouchDelta({ tap: true, phaseEnd: false, rightClick: false, scroll: true, dx: 12, dy: -8 });
      const f2 = encodeTouchDelta({ tap: false, phaseEnd: true, rightClick: true, scroll: false, dx: -300, dy: 512 });

      const multi = new Uint8Array(12);
      multi.set(f1, 0);
      multi.set(f2, 6);

      // Un-sliced multi-frame buffer (12 bytes) must be rejected as INVALID_LENGTH
      expectCodecError(() => decodeTouchDelta(multi), 'INVALID_LENGTH');

      // Exact frame slices decode independently despite non-zero byteOffset
      expect(decodeTouchDelta(multi.subarray(0, 6))).toEqual({
        tap: true,
        phaseEnd: false,
        rightClick: false,
        scroll: true,
        dx: 12,
        dy: -8,
      });
      expect(decodeTouchDelta(multi.subarray(6, 12))).toEqual({
        tap: false,
        phaseEnd: true,
        rightClick: true,
        scroll: false,
        dx: -300,
        dy: 512,
      });
      expect(decodeTouchDelta(f1.buffer)).toEqual({
        tap: true,
        phaseEnd: false,
        rightClick: false,
        scroll: true,
        dx: 12,
        dy: -8,
      });
    });

    it.each([0, 1, 2, 3, 4, 5, 7, 12])(
      'rejects TOUCH_DELTA with invalid length %i (INVALID_LENGTH)',
      (len) => {
        const buf = new Uint8Array(len);
        if (len > 0) buf[0] = OPCODE_TOUCH_DELTA;
        expectCodecError(() => decodeTouchDelta(buf), 'INVALID_LENGTH');
      }
    );

    it.each([0x00, 0x02, 0x03, 0xff])(
      'rejects TOUCH_DELTA with invalid opcode 0x%s (INVALID_OPCODE)',
      (opcode) => {
        expectCodecError(
          () => decodeTouchDelta(new Uint8Array([opcode, 0, 0, 0, 0, 0])),
          'INVALID_OPCODE'
        );
      }
    );

    it.each([
      { id: 'NaN dx', dx: Number.NaN, dy: 0 },
      { id: 'NaN dy', dx: 0, dy: Number.NaN },
      { id: 'non-number dx', dx: '12' as unknown as number, dy: 0 },
    ])('rejects invalid TOUCH_DELTA coordinate: $id (INVALID_PAYLOAD)', ({ dx, dy }) => {
      expectCodecError(
        () => encodeTouchDelta({ tap: false, phaseEnd: false, rightClick: false, scroll: false, dx, dy }),
        'INVALID_PAYLOAD'
      );
    });

    it.each([null, undefined, '010000000000', [1, 0, 0, 0, 0, 0]])(
      'rejects non-buffer input %o on decodeTouchDelta (INVALID_BUFFER)',
      (bad) => {
        expectCodecError(
          () => decodeTouchDelta(bad as unknown as Uint8Array),
          'INVALID_BUFFER'
        );
      }
    );
  });

  describe('0x02 UI_PREVIEW_JPEG', () => {
    // Exact byte-for-byte parity with `core/crates/tvos-protocol/src/binary.rs`
    const GOLDEN_PREVIEW_VECTORS = [
      {
        id: 'drmMasked=true, ts=0x12345678, minimal JPEG SOI..EOI',
        frame: {
          drmMasked: true,
          timestampMs: 0x12345678,
          jpeg: new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0xff, 0xd9]),
        },
        hex: [0x02, 0x01, 0x78, 0x56, 0x34, 0x12, 0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0xff, 0xd9],
      },
      {
        id: 'drmMasked=false, ts=0, 1-byte minimal payload (exact L=7)',
        frame: {
          drmMasked: false,
          timestampMs: 0,
          jpeg: new Uint8Array([0xff]),
        },
        hex: [0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff],
      },
      {
        id: 'drmMasked=true, ts=0xFFFFFFFF (max u32), 1-byte payload',
        frame: {
          drmMasked: true,
          timestampMs: 0xffffffff,
          jpeg: new Uint8Array([0xd9]),
        },
        hex: [0x02, 0x01, 0xff, 0xff, 0xff, 0xff, 0xd9],
      },
    ] as const;

    it.each(GOLDEN_PREVIEW_VECTORS)(
      'matches Rust golden bytes for $id',
      ({ frame, hex }) => {
        const encoded = encodePreviewFrame(frame);
        expect(Array.from(encoded)).toEqual([...hex]);

        const decoded = decodePreviewFrame(new Uint8Array(hex));
        expect(decoded.drmMasked).toBe(frame.drmMasked);
        expect(decoded.timestampMs).toBe(frame.timestampMs);
        expect(Array.from(decoded.jpeg)).toEqual(Array.from(frame.jpeg));
      }
    );

    const TIMESTAMP_BVA_CASES = [
      { id: 'negative (-1) clamps to 0', input: -1, want: 0 },
      { id: 'negative fraction (-0.4) clamps to 0', input: -0.4, want: 0 },
      { id: 'exact min (0)', input: 0, want: 0 },
      { id: 'fractional round up (1.6 -> 2)', input: 1.6, want: 2 },
      { id: 'u32::MAX - 1', input: 0xfffffffe, want: 0xfffffffe },
      { id: 'exact u32::MAX (0xFFFFFFFF)', input: 0xffffffff, want: 0xffffffff },
      { id: 'overflow u32::MAX + 1 clamps to 0xFFFFFFFF', input: 0x100000000, want: 0xffffffff },
    ] as const;

    it.each(TIMESTAMP_BVA_CASES)(
      'clamps and rounds timestampMs at boundary: $id',
      ({ input, want }) => {
        const encoded = encodePreviewFrame({
          drmMasked: false,
          timestampMs: input,
          jpeg: new Uint8Array([0xff, 0xd8]),
        });
        expect(decodePreviewFrame(encoded).timestampMs).toBe(want);
      }
    );

    it.each([0, 1, 2, 3, 4, 5, 6])(
      'rejects truncated UI_PREVIEW_JPEG of length %i (INVALID_LENGTH)',
      (len) => {
        const buf = new Uint8Array(len);
        if (len > 0) buf[0] = OPCODE_UI_PREVIEW_JPEG;
        expectCodecError(() => decodePreviewFrame(buf), 'INVALID_LENGTH');
      }
    );

    it.each([
      { byte: 0, expected: false },
      { byte: 1, expected: true },
    ])('accepts drmMasked flag byte $byte -> $expected', ({ byte, expected }) => {
      const decoded = decodePreviewFrame(new Uint8Array([0x02, byte, 0x05, 0x00, 0x00, 0x00, 0xaa]));
      expect(decoded.drmMasked).toBe(expected);
      expect(decoded.timestampMs).toBe(5);
      expect(Array.from(decoded.jpeg)).toEqual([0xaa]);
    });

    it.each([2, 3, 127, 255])(
      'rejects invalid drmMasked flag byte %i (INVALID_PAYLOAD)',
      (drmByte) => {
        expectCodecError(
          () => decodePreviewFrame(new Uint8Array([0x02, drmByte, 0x01, 0x00, 0x00, 0x00, 0xff])),
          'INVALID_PAYLOAD'
        );
      }
    );

    it.each([0x00, 0x01, 0x03, 0xff])(
      'rejects UI_PREVIEW_JPEG with invalid opcode 0x%s (INVALID_OPCODE)',
      (opcode) => {
        expectCodecError(
          () => decodePreviewFrame(new Uint8Array([opcode, 0x00, 0x01, 0x00, 0x00, 0x00, 0xff])),
          'INVALID_OPCODE'
        );
      }
    );

    it.each([Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])(
      'rejects non-finite timestampMs %s on encode (INVALID_PAYLOAD)',
      (timestampMs) => {
        expectCodecError(
          () =>
            encodePreviewFrame({
              drmMasked: false,
              timestampMs,
              jpeg: new Uint8Array([0xff]),
            }),
          'INVALID_PAYLOAD'
        );
      }
    );

    it('rejects empty jpeg payload and non-Uint8Array payload (INVALID_PAYLOAD)', () => {
      expectCodecError(
        () => encodePreviewFrame({ drmMasked: false, timestampMs: 100, jpeg: new Uint8Array(0) }),
        'INVALID_PAYLOAD'
      );
      expectCodecError(
        () =>
          encodePreviewFrame({
            drmMasked: false,
            timestampMs: 100,
            jpeg: [0xff, 0xd8] as unknown as Uint8Array,
          }),
        'INVALID_PAYLOAD'
      );
    });

    it.each([null, undefined, '020000000000ff', [2, 0, 0, 0, 0, 0, 255]])(
      'rejects non-buffer input %o on decodePreviewFrame (INVALID_BUFFER)',
      (bad) => {
        expectCodecError(
          () => decodePreviewFrame(bad as unknown as Uint8Array),
          'INVALID_BUFFER'
        );
      }
    );

    it('handles multi-frame contiguous buffers and isolates decoded jpeg copy from mutations', () => {
      const p1 = encodePreviewFrame({
        drmMasked: false,
        timestampMs: 1000,
        jpeg: new Uint8Array([0xff, 0xd8, 0x01, 0xff, 0xd9]),
      });
      const p2 = encodePreviewFrame({
        drmMasked: true,
        timestampMs: 2000,
        jpeg: new Uint8Array([0xff, 0xd8, 0x02, 0xff, 0xd9]),
      });

      const combined = new Uint8Array(p1.byteLength + p2.byteLength);
      combined.set(p1, 0);
      combined.set(p2, p1.byteLength);

      const d1 = decodePreviewFrame(combined.subarray(0, p1.byteLength));
      const d2 = decodePreviewFrame(combined.subarray(p1.byteLength));

      // Mutate source backing buffer after decode: decoded payloads must stay immutable
      combined.fill(0x00);

      expect(d1).toEqual({
        drmMasked: false,
        timestampMs: 1000,
        jpeg: new Uint8Array([0xff, 0xd8, 0x01, 0xff, 0xd9]),
      });
      expect(d2).toEqual({
        drmMasked: true,
        timestampMs: 2000,
        jpeg: new Uint8Array([0xff, 0xd8, 0x02, 0xff, 0xd9]),
      });
    });

    it('round-trips large 256 KiB JPEG payload with max u32 timestampMs', () => {
      const largeJpeg = new Uint8Array(256 * 1024);
      largeJpeg[0] = 0xff;
      largeJpeg[1] = 0xd8;
      largeJpeg[largeJpeg.length - 2] = 0xff;
      largeJpeg[largeJpeg.length - 1] = 0xd9;

      const encoded = encodePreviewFrame({
        drmMasked: true,
        timestampMs: 0xffffffff,
        jpeg: largeJpeg,
      });
      expect(encoded.byteLength).toBe(6 + largeJpeg.byteLength);

      const decoded = decodePreviewFrame(encoded);
      expect(decoded.drmMasked).toBe(true);
      expect(decoded.timestampMs).toBe(0xffffffff);
      expect(decoded.jpeg.byteLength).toBe(largeJpeg.byteLength);
      expect(decoded.jpeg[0]).toBe(0xff);
      expect(decoded.jpeg[decoded.jpeg.length - 1]).toBe(0xd9);
    });
  });
});
