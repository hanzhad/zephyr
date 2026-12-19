import { describe, expect, it } from 'vitest';
import { resolveCacheUri } from '../src/cache-uri.js';

describe('resolveCacheUri', () => {
  it('passes http(s) and data URIs through unchanged', () => {
    expect(resolveCacheUri('https://example.com/a.jpg')).toBe('https://example.com/a.jpg');
    expect(resolveCacheUri('http://192.168.1.2/img.png')).toBe('http://192.168.1.2/img.png');
    expect(resolveCacheUri('data:image/png;base64,AAAA')).toBe('data:image/png;base64,AAAA');
  });

  it('maps cache:// URIs to baseHttpUrl in host mode', () => {
    expect(resolveCacheUri('cache://logo/ch_104.webp', 'http://192.168.1.14:8080/')).toBe(
      'http://192.168.1.14:8080/cache/logo/ch_104.webp'
    );
    expect(resolveCacheUri('cache://poster/movie_1', 'http://localhost:8080')).toBe(
      'http://localhost:8080/cache/poster/movie_1'
    );
  });

  it('generates deterministic inline SVG data URIs for logo, poster, and thumb offline', () => {
    const logoA = resolveCacheUri('cache://logo/ch_104.webp');
    const logoB = resolveCacheUri('cache://logo/ch_104.webp');
    const poster = resolveCacheUri('cache://poster/interstellar');
    const thumb = resolveCacheUri('cache://thumb/yt_demo_01');

    expect(logoA).toBe(logoB);
    expect(logoA.startsWith('data:image/svg+xml;utf8,')).toBe(true);
    expect(decodeURIComponent(logoA)).toContain('width="160" height="90"');
    expect(decodeURIComponent(poster)).toContain('width="300" height="450"');
    expect(decodeURIComponent(thumb)).toContain('width="320" height="180"');
    expect(logoA).not.toBe(poster);
  });
});
