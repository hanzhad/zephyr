import { describe, expect, it } from 'vitest';
import {
  ProtocolCodecError,
  decodePreviewFrame,
  decodeTouchDelta,
  encodePreviewFrame,
  encodeTouchDelta,
} from '../src/binary.js';

describe('binary codecs', () => {
  describe('0x01 TOUCH_DELTA', () => {
    it('encodes and decodes exact 6-byte little-endian frame with all flags', () => {
      const encoded = encodeTouchDelta({
        tap: true,
        phaseEnd: true,
        rightClick: true,
        scroll: true,
        dx: -1234,
        dy: 4567,
      });

      expect(encoded).toBeInstanceOf(Uint8Array);
      expect(encoded.byteLength).toBe(6);
      expect(encoded[0]).toBe(0x01);
      expect(encoded[1]).toBe(0x0f);

      const view = new DataView(encoded.buffer, encoded.byteOffset, encoded.byteLength);
      expect(view.getInt16(2, true)).toBe(-1234);
      expect(view.getInt16(4, true)).toBe(4567);

      const decoded = decodeTouchDelta(encoded);
      expect(decoded).toEqual({
        tap: true,
        phaseEnd: true,
        rightClick: true,
        scroll: true,
        dx: -1234,
        dy: 4567,
      });
    });

    it('clamps dx and dy to i16 range [-32768, 32767]', () => {
      const encoded = encodeTouchDelta({
        tap: false,
        phaseEnd: false,
        rightClick: false,
        scroll: false,
        dx: 99999,
        dy: -99999,
      });

      expect(decodeTouchDelta(encoded)).toEqual({
        tap: false,
        phaseEnd: false,
        rightClick: false,
        scroll: false,
        dx: 32767,
        dy: -32768,
      });
    });

    it('decodes ArrayBuffer and sliced Uint8Array views', () => {
      const raw = encodeTouchDelta({
        tap: true,
        phaseEnd: false,
        rightClick: false,
        scroll: true,
        dx: 12,
        dy: -8,
      });
      const padded = new Uint8Array(10);
      padded.set(raw, 3);
      const slice = padded.subarray(3, 9);

      expect(decodeTouchDelta(raw.buffer)).toEqual({
        tap: true,
        phaseEnd: false,
        rightClick: false,
        scroll: true,
        dx: 12,
        dy: -8,
      });
      expect(decodeTouchDelta(slice)).toEqual({
        tap: true,
        phaseEnd: false,
        rightClick: false,
        scroll: true,
        dx: 12,
        dy: -8,
      });
    });

    it('rejects invalid lengths, opcodes, and NaN coordinates', () => {
      expect(() => decodeTouchDelta(new Uint8Array(0))).toThrowError(ProtocolCodecError);
      expect(() => decodeTouchDelta(new Uint8Array(5))).toThrowError(ProtocolCodecError);
      expect(() => decodeTouchDelta(new Uint8Array(7))).toThrowError(ProtocolCodecError);

      const badOpcode = new Uint8Array([0x02, 0x00, 0x00, 0x00, 0x00, 0x00]);
      expect(() => decodeTouchDelta(badOpcode)).toThrowError(ProtocolCodecError);
      expect(() =>
        decodeTouchDelta(new Uint8Array([0x00, 0x00, 0x00, 0x00, 0x00, 0x00]))
      ).toThrowError(ProtocolCodecError);

      expect(() =>
        encodeTouchDelta({
          tap: false,
          phaseEnd: false,
          rightClick: false,
          scroll: false,
          dx: Number.NaN,
          dy: 0,
        })
      ).toThrowError(ProtocolCodecError);

      expect(() =>
        encodeTouchDelta({
          tap: false,
          phaseEnd: false,
          rightClick: false,
          scroll: false,
          dx: 0,
          dy: Number.NaN,
        })
      ).toThrowError(ProtocolCodecError);
    });

    it('round-trips all 16 flag combinations with exact i16 bounds [-32768, 32767]', () => {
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
        expect(encoded.byteLength).toBe(6);
        expect(encoded[1]).toBe(mask);
        expect(decodeTouchDelta(encoded)).toEqual(frame);
      }
    });
  });

  describe('0x02 UI_PREVIEW_JPEG', () => {
    it('encodes and decodes header + JPEG payload in little-endian', () => {
      const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0xff, 0xd9]);
      const encoded = encodePreviewFrame({
        drmMasked: true,
        timestampMs: 0x12345678,
        jpeg,
      });

      expect(encoded.byteLength).toBe(6 + jpeg.byteLength);
      expect(encoded[0]).toBe(0x02);
      expect(encoded[1]).toBe(1);

      const view = new DataView(encoded.buffer, encoded.byteOffset, encoded.byteLength);
      expect(view.getUint32(2, true)).toBe(0x12345678);

      const decoded = decodePreviewFrame(encoded);
      expect(decoded.drmMasked).toBe(true);
      expect(decoded.timestampMs).toBe(0x12345678);
      expect(Array.from(decoded.jpeg)).toEqual(Array.from(jpeg));
    });

    it('handles max u32 timestampMs (0xFFFFFFFF), drmMasked 0/1, and large JPEG payloads', () => {
      const largeJpeg = new Uint8Array(256 * 1024);
      largeJpeg[0] = 0xff;
      largeJpeg[1] = 0xd8;
      largeJpeg[largeJpeg.length - 2] = 0xff;
      largeJpeg[largeJpeg.length - 1] = 0xd9;

      for (const drmMasked of [false, true]) {
        const encoded = encodePreviewFrame({
          drmMasked,
          timestampMs: 0xffffffff,
          jpeg: largeJpeg,
        });
        expect(encoded.byteLength).toBe(6 + largeJpeg.byteLength);
        const decoded = decodePreviewFrame(encoded);
        expect(decoded.drmMasked).toBe(drmMasked);
        expect(decoded.timestampMs).toBe(0xffffffff);
        expect(decoded.jpeg.byteLength).toBe(largeJpeg.byteLength);
        expect(decoded.jpeg[0]).toBe(0xff);
        expect(decoded.jpeg[decoded.jpeg.length - 1]).toBe(0xd9);
      }
    });

    it('rejects malformed lengths, opcodes, drmMasked > 1, and empty jpeg', () => {
      expect(() => decodePreviewFrame(new Uint8Array(6))).toThrowError(ProtocolCodecError);
      expect(() =>
        decodePreviewFrame(new Uint8Array([0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0xff]))
      ).toThrowError(ProtocolCodecError);
      expect(() =>
        decodePreviewFrame(new Uint8Array([0x02, 0x02, 0x01, 0x00, 0x00, 0x00, 0xff]))
      ).toThrowError(ProtocolCodecError);
      expect(() =>
        encodePreviewFrame({
          drmMasked: false,
          timestampMs: 100,
          jpeg: new Uint8Array(0),
        })
      ).toThrowError(ProtocolCodecError);
    });
  });
});
