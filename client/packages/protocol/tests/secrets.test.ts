import { describe, expect, it } from 'vitest';
import {
  containsSecretPattern,
  redactSecretPatterns,
  sanitizeOnboardingInput,
} from '../src/secrets.js';

describe('secrets guard', () => {
  it('detects Google API keys, OAuth secrets, Bearer tokens, and OAuth tokens', () => {
    expect(containsSecretPattern('AIzaSyDummyGoogleApiKey1234567890')).toBe(true);
    expect(containsSecretPattern('GOCSPX-abcDEF123456_secret')).toBe(true);
    expect(containsSecretPattern('Authorization: Bearer eyJhbGciOiJIUzI1NiJ9')).toBe(true);
    expect(containsSecretPattern('ya29.a0AfH6SMBxDummyAccessToken')).toBe(true);
    expect(containsSecretPattern('1//0gDummyRefreshToken12345')).toBe(true);
    expect(containsSecretPattern('1234567890-abc.apps.googleusercontent.com')).toBe(true);

    expect(containsSecretPattern('KQX-7MD-P4W')).toBe(false);
    expect(containsSecretPattern('https://google.com/device')).toBe(false);
    expect(containsSecretPattern('YouTube Sign-in')).toBe(false);
  });

  it('detects and redacts key=value, header, and GetLink stream URL secret patterns matching Rust', () => {
    const secrets = [
      'API_KEY=supersecret123',
      'api-key=supersecret123',
      'token=my_secret_token_99',
      'https://example.com/watch?id=1&id_token=tok12345',
      'password=hunter2_secret',
      'passwd=hunter2_secret',
      'secret=top_secret_val',
      'cookie=sid_xyz123',
      'authorization: Basic dXNlcjpwYXNz',
      'Cookie: session=abc123',
      'https://api.sweet.tv/MovieService/GetLink.json?movie_id=42',
      'https://api.sweet.tv/TvService/GetLink.json?channel_id=101',
      'https://api.sweet.tv/v2/getlink?id=99',
      'MovieService/GetLink.json?movie_id=42',
    ];
    for (const s of secrets) {
      expect(containsSecretPattern(s), `expected secret match for: ${s}`).toBe(true);
    }

    expect(
      redactSecretPatterns('url=https://api.sweet.tv/MovieService/GetLink.json?movie_id=42')
    ).toBe('url=[REDACTED]');
    expect(redactSecretPatterns('https://api.sweet.tv/TvService/GetLink.json?channel_id=101')).toBe(
      '[REDACTED]'
    );

    const safe = [
      'https://sweet.tv/addDevice?connectCode=KQX7MD',
      'https://cdn.example.com/hls/master.m3u8',
      'https://cdn.example.com/vod/movie.mp4',
      'МастерШеф 14',
      'СТБ HD',
    ];
    for (const s of safe) {
      expect(containsSecretPattern(s), `unexpected secret match for: ${s}`).toBe(false);
    }
  });

  it('redacts secrets recursively in onboarding strings and objects', () => {
    const dirty = {
      service: 'youtube',
      title: { tv: 'Key AIzaSyDummyGoogleApiKey1234567890', phone: 'Secret GOCSPX-testSecret99' },
      apiKey: 'plain-secret-value',
      steps: [{ id: 's1', tv: 'Bearer tok_abc12345', phone: 'Normal step text' }],
    };

    const clean = sanitizeOnboardingInput(dirty);
    expect(containsSecretPattern(JSON.stringify(clean))).toBe(false);
    expect(clean.title.tv).toContain('[REDACTED]');
    expect(clean.title.phone).toContain('[REDACTED]');
    expect(clean.apiKey).toBe('[REDACTED]');
    expect(clean.steps[0].tv).toContain('[REDACTED]');
    expect(clean.steps[0].phone).toBe('Normal step text');
  });
});
