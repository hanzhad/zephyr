const SECRET_PATTERNS: readonly RegExp[] = [
  /AIza[0-9A-Za-z_-]{8,}/g,
  /GOCSPX-[0-9A-Za-z_-]{6,}/g,
  /\bBearer\s+[A-Za-z0-9._~+/=-]{4,}/gi,
  /ya29\.[0-9A-Za-z_-]{6,}/g,
  /1\/\/[0-9A-Za-z_-]{10,}/g,
  /[0-9]{6,}-[0-9a-zA-Z_-]+\.apps\.googleusercontent\.com/g,
  /eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}(?:\.[A-Za-z0-9_-]+)?/g,
  /\b(?:refresh_token|access_token|client_secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{6,}["']?/gi,
  /\b(?:authorization|cookie)\s*:\s*\S+/gi,
  /(?:^|[?&;\s,])(?:token|access_token|refresh_token|id_token|api[_-]?key|client_secret|password|passwd|secret|cookie|auth|authorization)\s*=\s*[^\s&]+/gi,
  /(?:https?:\/\/[^\s"'<>]*)?(?:(?:movie|tv)service\/getlink|\/getlink)(?:\.json)?\b(?:[?#][^\s"'<>]*)?/gi,
];

const SENSITIVE_FIELD_NAMES = new Set([
  'apikey',
  'api_key',
  'clientsecret',
  'client_secret',
  'accesstoken',
  'access_token',
  'refreshtoken',
  'refresh_token',
  'secret',
  'token',
  'authorization',
]);

export function containsSecretPattern(text: string): boolean {
  if (typeof text !== 'string' || text.length === 0) {
    return false;
  }
  for (const rx of SECRET_PATTERNS) {
    rx.lastIndex = 0;
    if (rx.test(text)) {
      return true;
    }
  }
  return false;
}

export function redactSecretPatterns(
  text: string,
  replacement = '[REDACTED]'
): string {
  if (typeof text !== 'string' || text.length === 0) {
    return text;
  }
  let result = text;
  for (const rx of SECRET_PATTERNS) {
    rx.lastIndex = 0;
    result = result.replace(rx, replacement);
  }
  return result;
}

export function sanitizeOnboardingInput(input: string): string;
export function sanitizeOnboardingInput<T extends Record<string, unknown>>(
  input: T
): T;
export function sanitizeOnboardingInput<T>(input: T): T;
export function sanitizeOnboardingInput(input: unknown): unknown {
  if (typeof input === 'string') {
    return redactSecretPatterns(input);
  }
  if (Array.isArray(input)) {
    return input.map((item) => sanitizeOnboardingInput(item));
  }
  if (input !== null && typeof input === 'object') {
    const out: Record<string, unknown> = {};
    for (const [key, val] of Object.entries(input as Record<string, unknown>)) {
      if (
        SENSITIVE_FIELD_NAMES.has(key.toLowerCase()) &&
        typeof val === 'string' &&
        val.length > 0
      ) {
        out[key] = '[REDACTED]';
      } else {
        out[key] = sanitizeOnboardingInput(val);
      }
    }
    return out;
  }
  return input;
}
