import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PKG_ROOT = path.resolve(__dirname, "..");
const SRC_DIR = path.join(PKG_ROOT, "src");
const FIXTURES_DIR = path.join(PKG_ROOT, "fixtures");

const REQUIRED_EXPORTED_TYPES = [
  "UiFrame",
  "DrawOp",
  "TextureKey",
  "TextureFormat",
  "ViewportSpec",
  "OsEvent",
  "ClientCommand",
  "AudioControlCmd",
  "CoreEvent",
  "ProviderError",
  "MediaItem",
];

const REQUIRED_FIXTURES = [
  "ui_frame.json",
  "os_event.json",
  "client_command.json",
  "core_event.json",
  "provider_error.json",
  "media_item.json",
];

const DRAW_OP_VARIANTS = [
  "Rect",
  "LinearGradient",
  "ShadowQuad",
  "TexturedQuad",
  "PushClip",
  "PopClip",
];

const ASSET_VARIANTS = new Set(["Thumb", "Poster", "Backdrop", "Logo"]);
const TEXTURE_FORMATS = new Set(["Rgba8", "Alpha8"]);
const KEY_CODES = new Set([
  "Up",
  "Down",
  "Left",
  "Right",
  "Select",
  "Back",
  "Home",
  "PlayPause",
  "VolumeUp",
  "VolumeDown",
  "Mute",
]);
const AUDIO_OUTPUT_KINDS = new Set([
  "Preferred",
  "Bluetooth",
  "Hdmi",
  "Jack",
  "Null",
]);
const TOAST_KINDS = new Set(["Info", "Warning", "Error", "AudioFallback"]);
const PLAYBACK_PHASES = new Set([
  "Idle",
  "Resolving",
  "Playing",
  "Paused",
  "Error",
]);
const MEDIA_KINDS = new Set(["LiveChannel", "Movie", "Series", "Episode"]);
const DRM_SCHEMES = new Set(["None", "Widevine", "PlayReady", "FairPlay"]);

function listFilesRecursive(dir, predicate = () => true) {
  if (!fs.existsSync(dir)) return [];
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...listFilesRecursive(full, predicate));
    } else if (entry.isFile() && predicate(full)) {
      out.push(full);
    }
  }
  return out.sort();
}

function readAllTsSources() {
  const files = listFilesRecursive(
    SRC_DIR,
    (f) => f.endsWith(".ts") && !f.endsWith(".test.ts"),
  );
  assert.ok(files.length > 0, `Expected TypeScript files under ${SRC_DIR}`);
  return files.map((file) => ({
    file,
    rel: path.relative(PKG_ROOT, file),
    content: fs.readFileSync(file, "utf8"),
  }));
}

function extractTypeAliasBody(combined, typeName) {
  const re = new RegExp(
    `export\\s+(?:type|interface)\\s+${typeName}\\b[^=;{]*[=]?\\s*([\\s\\S]*?)(?:;|\\n(?=export\\s))`,
  );
  const match = combined.match(re);
  if (match) return match[1].trim();

  const ifaceRe = new RegExp(
    `export\\s+interface\\s+${typeName}\\b\\s*(\\{[\\s\\S]*?\\})`,
  );
  const ifaceMatch = combined.match(ifaceRe);
  return ifaceMatch ? ifaceMatch[1].trim() : null;
}

function splitTopLevelUnion(body) {
  const parts = [];
  let depth = 0;
  let current = "";
  for (let i = 0; i < body.length; i++) {
    const ch = body[i];
    if (ch === "{" || ch === "(" || ch === "[") depth++;
    else if (ch === "}" || ch === ")" || ch === "]") depth--;
    else if (ch === "|" && depth === 0) {
      if (current.trim()) parts.push(current.trim());
      current = "";
      continue;
    }
    current += ch;
  }
  if (current.trim()) parts.push(current.trim());
  return parts;
}

function isPlainObject(v) {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

function assertExactKeys(obj, expectedKeys, label) {
  assert.ok(isPlainObject(obj), `${label} must be a JSON object`);
  const actual = Object.keys(obj).sort();
  const expected = [...expectedKeys].sort();
  assert.deepEqual(
    actual,
    expected,
    `${label} keys mismatch: expected [${expected.join(", ")}], got [${actual.join(", ")}]`,
  );
}

function assertNonNegInt(v, label) {
  assert.ok(
    typeof v === "number" && Number.isInteger(v) && v >= 0,
    `${label} must be a non-negative integer, got ${JSON.stringify(v)}`,
  );
}

function assertU8(v, label) {
  assertNonNegInt(v, label);
  assert.ok(v <= 255, `${label} must be <= 255, got ${v}`);
}

function assertFiniteNum(v, label) {
  assert.ok(
    typeof v === "number" && Number.isFinite(v),
    `${label} must be a finite number, got ${JSON.stringify(v)}`,
  );
}

function assertString(v, label) {
  assert.ok(
    typeof v === "string",
    `${label} must be a string, got ${JSON.stringify(v)}`,
  );
}

function assertNullableString(v, label) {
  assert.ok(
    v === null || typeof v === "string",
    `${label} must be string | null, got ${JSON.stringify(v)}`,
  );
}

function assertNullableNonNegInt(v, label) {
  if (v === null) return;
  assertNonNegInt(v, label);
}

function assertBool(v, label) {
  assert.ok(
    typeof v === "boolean",
    `${label} must be a boolean, got ${JSON.stringify(v)}`,
  );
}

function assertEnumString(v, allowed, label) {
  assertString(v, label);
  assert.ok(
    allowed.has(v),
    `${label} must be one of [${[...allowed].join(", ")}], got ${JSON.stringify(v)}`,
  );
}

function assertSingleVariantTag(obj, label) {
  assert.ok(isPlainObject(obj), `${label} must be an externally tagged object`);
  const keys = Object.keys(obj);
  assert.equal(
    keys.length,
    1,
    `${label} must have exactly 1 variant tag key, got [${keys.join(", ")}]`,
  );
  return keys[0];
}

function validateRectU32(v, label) {
  assertExactKeys(v, ["x", "y", "width", "height"], label);
  assertNonNegInt(v.x, `${label}.x`);
  assertNonNegInt(v.y, `${label}.y`);
  assertNonNegInt(v.width, `${label}.width`);
  assertNonNegInt(v.height, `${label}.height`);
}

function validateColorRgba(v, label) {
  assertExactKeys(v, ["r", "g", "b", "a"], label);
  assertU8(v.r, `${label}.r`);
  assertU8(v.g, `${label}.g`);
  assertU8(v.b, `${label}.b`);
  assertU8(v.a, `${label}.a`);
}

function validateUvRect(v, label) {
  assertExactKeys(v, ["u0", "v0", "u1", "v1"], label);
  assertFiniteNum(v.u0, `${label}.u0`);
  assertFiniteNum(v.v0, `${label}.v0`);
  assertFiniteNum(v.u1, `${label}.u1`);
  assertFiniteNum(v.v1, `${label}.v1`);
}

function validateTextureKey(v, label) {
  const tag = assertSingleVariantTag(v, label);
  if (tag === "Asset") {
    assertExactKeys(v.Asset, ["id", "variant"], `${label}.Asset`);
    assertString(v.Asset.id, `${label}.Asset.id`);
    assertEnumString(v.Asset.variant, ASSET_VARIANTS, `${label}.Asset.variant`);
  } else if (tag === "GlyphAtlas") {
    assertNonNegInt(v.GlyphAtlas, `${label}.GlyphAtlas`);
  } else {
    assert.fail(`${label} has unknown TextureKey variant: ${tag}`);
  }
}

function validateDrawOp(v, label) {
  if (v === "PopClip") return;
  const tag = assertSingleVariantTag(v, label);
  assert.notEqual(tag, "GlyphRun", `${label} must not contain GlyphRun`);
  switch (tag) {
    case "Rect":
      assertExactKeys(v.Rect, ["dst", "color", "radius"], `${label}.Rect`);
      validateRectU32(v.Rect.dst, `${label}.Rect.dst`);
      validateColorRgba(v.Rect.color, `${label}.Rect.color`);
      assertFiniteNum(v.Rect.radius, `${label}.Rect.radius`);
      break;
    case "LinearGradient":
      assertExactKeys(
        v.LinearGradient,
        ["dst", "start", "end", "angle_deg"],
        `${label}.LinearGradient`,
      );
      validateRectU32(v.LinearGradient.dst, `${label}.LinearGradient.dst`);
      validateColorRgba(v.LinearGradient.start, `${label}.LinearGradient.start`);
      validateColorRgba(v.LinearGradient.end, `${label}.LinearGradient.end`);
      assertFiniteNum(
        v.LinearGradient.angle_deg,
        `${label}.LinearGradient.angle_deg`,
      );
      break;
    case "ShadowQuad":
      assertExactKeys(
        v.ShadowQuad,
        ["dst", "color", "spread", "radius"],
        `${label}.ShadowQuad`,
      );
      validateRectU32(v.ShadowQuad.dst, `${label}.ShadowQuad.dst`);
      validateColorRgba(v.ShadowQuad.color, `${label}.ShadowQuad.color`);
      assertFiniteNum(v.ShadowQuad.spread, `${label}.ShadowQuad.spread`);
      assertFiniteNum(v.ShadowQuad.radius, `${label}.ShadowQuad.radius`);
      break;
    case "TexturedQuad":
      assertExactKeys(
        v.TexturedQuad,
        ["key", "src_uv", "dst", "tint"],
        `${label}.TexturedQuad`,
      );
      validateTextureKey(v.TexturedQuad.key, `${label}.TexturedQuad.key`);
      validateUvRect(v.TexturedQuad.src_uv, `${label}.TexturedQuad.src_uv`);
      validateRectU32(v.TexturedQuad.dst, `${label}.TexturedQuad.dst`);
      validateColorRgba(v.TexturedQuad.tint, `${label}.TexturedQuad.tint`);
      break;
    case "PushClip":
      assertExactKeys(v.PushClip, ["rect"], `${label}.PushClip`);
      validateRectU32(v.PushClip.rect, `${label}.PushClip.rect`);
      break;
    default:
      assert.fail(`${label} has unknown DrawOp variant: ${tag}`);
  }
}

function validateUiFrame(v, label) {
  assertExactKeys(
    v,
    ["frame_id", "surface_epoch", "viewport", "dirty_rects", "ops"],
    label,
  );
  assert.ok(
    !("has_visible_osd" in v),
    `${label} must not contain has_visible_osd`,
  );
  assertNonNegInt(v.frame_id, `${label}.frame_id`);
  assertNonNegInt(v.surface_epoch, `${label}.surface_epoch`);
  validateRectU32(v.viewport, `${label}.viewport`);
  assert.ok(Array.isArray(v.dirty_rects), `${label}.dirty_rects must be array`);
  v.dirty_rects.forEach((r, i) =>
    validateRectU32(r, `${label}.dirty_rects[${i}]`),
  );
  assert.ok(Array.isArray(v.ops), `${label}.ops must be array`);
  v.ops.forEach((op, i) => validateDrawOp(op, `${label}.ops[${i}]`));
}

function validateAudioRoute(v, label) {
  assertExactKeys(v, ["kind", "device_id", "label"], label);
  assertEnumString(v.kind, AUDIO_OUTPUT_KINDS, `${label}.kind`);
  assertString(v.device_id, `${label}.device_id`);
  assertString(v.label, `${label}.label`);
}

function validateOsEvent(v, label) {
  const tag = assertSingleVariantTag(v, label);
  switch (tag) {
    case "AudioRouteLost":
      assertExactKeys(
        v.AudioRouteLost,
        ["device_id", "reason"],
        `${label}.AudioRouteLost`,
      );
      assertString(
        v.AudioRouteLost.device_id,
        `${label}.AudioRouteLost.device_id`,
      );
      assertString(v.AudioRouteLost.reason, `${label}.AudioRouteLost.reason`);
      break;
    case "AudioRouteChanged":
      assertExactKeys(
        v.AudioRouteChanged,
        ["route", "is_fallback"],
        `${label}.AudioRouteChanged`,
      );
      validateAudioRoute(
        v.AudioRouteChanged.route,
        `${label}.AudioRouteChanged.route`,
      );
      assertBool(
        v.AudioRouteChanged.is_fallback,
        `${label}.AudioRouteChanged.is_fallback`,
      );
      break;
    case "HardwareKey":
      assertEnumString(v.HardwareKey, KEY_CODES, `${label}.HardwareKey`);
      break;
    default:
      assert.fail(`${label} has unknown OsEvent variant: ${tag}`);
  }
}

function validateAudioControlCmd(v, label) {
  const tag = assertSingleVariantTag(v, label);
  switch (tag) {
    case "SetVolume":
      assertExactKeys(v.SetVolume, ["level_pct"], `${label}.SetVolume`);
      assert.ok(
        !("expected_gen" in v.SetVolume),
        `${label}.SetVolume must not contain expected_gen`,
      );
      assertU8(v.SetVolume.level_pct, `${label}.SetVolume.level_pct`);
      break;
    case "SetMute":
      assertExactKeys(v.SetMute, ["muted"], `${label}.SetMute`);
      assert.ok(
        !("expected_gen" in v.SetMute),
        `${label}.SetMute must not contain expected_gen`,
      );
      assertBool(v.SetMute.muted, `${label}.SetMute.muted`);
      break;
    case "SelectDevice":
      assertExactKeys(
        v.SelectDevice,
        ["device_id"],
        `${label}.SelectDevice`,
      );
      assert.ok(
        !("expected_gen" in v.SelectDevice),
        `${label}.SelectDevice must not contain expected_gen`,
      );
      assertString(
        v.SelectDevice.device_id,
        `${label}.SelectDevice.device_id`,
      );
      break;
    default:
      assert.fail(`${label} has unknown AudioControlCmd variant: ${tag}`);
  }
}

function validateClientCommand(v, label) {
  const tag = assertSingleVariantTag(v, label);
  switch (tag) {
    case "Play":
      assertExactKeys(v.Play, ["media_id", "gen"], `${label}.Play`);
      assertString(v.Play.media_id, `${label}.Play.media_id`);
      assertNonNegInt(v.Play.gen, `${label}.Play.gen`);
      break;
    case "Stop":
      assertExactKeys(v.Stop, ["expected_gen"], `${label}.Stop`);
      assertNonNegInt(v.Stop.expected_gen, `${label}.Stop.expected_gen`);
      break;
    case "Pause":
      assertExactKeys(v.Pause, ["expected_gen"], `${label}.Pause`);
      assertNonNegInt(v.Pause.expected_gen, `${label}.Pause.expected_gen`);
      break;
    case "Resume":
      assertExactKeys(v.Resume, ["expected_gen"], `${label}.Resume`);
      assertNonNegInt(v.Resume.expected_gen, `${label}.Resume.expected_gen`);
      break;
    case "Seek":
      assertExactKeys(
        v.Seek,
        ["expected_gen", "position_sec"],
        `${label}.Seek`,
      );
      assertNonNegInt(v.Seek.expected_gen, `${label}.Seek.expected_gen`);
      assertNonNegInt(v.Seek.position_sec, `${label}.Seek.position_sec`);
      break;
    case "AudioControl":
      validateAudioControlCmd(v.AudioControl, `${label}.AudioControl`);
      break;
    case "Resync":
      assertExactKeys(v.Resync, ["since_rev"], `${label}.Resync`);
      assertNonNegInt(v.Resync.since_rev, `${label}.Resync.since_rev`);
      break;
    case "HardwareKey":
      assertEnumString(v.HardwareKey, KEY_CODES, `${label}.HardwareKey`);
      break;
    default:
      assert.fail(`${label} has unknown ClientCommand variant: ${tag}`);
  }
}

function validateCoreEvent(v, label) {
  const tag = assertSingleVariantTag(v, label);
  switch (tag) {
    case "Toast":
      assertExactKeys(v.Toast, ["kind", "message"], `${label}.Toast`);
      assertEnumString(v.Toast.kind, TOAST_KINDS, `${label}.Toast.kind`);
      assertString(v.Toast.message, `${label}.Toast.message`);
      break;
    case "PlaybackState":
      assertExactKeys(
        v.PlaybackState,
        ["state_rev", "snapshot"],
        `${label}.PlaybackState`,
      );
      assertNonNegInt(
        v.PlaybackState.state_rev,
        `${label}.PlaybackState.state_rev`,
      );
      assertExactKeys(
        v.PlaybackState.snapshot,
        ["phase", "gen", "media_id", "position_sec"],
        `${label}.PlaybackState.snapshot`,
      );
      assertEnumString(
        v.PlaybackState.snapshot.phase,
        PLAYBACK_PHASES,
        `${label}.PlaybackState.snapshot.phase`,
      );
      assertNonNegInt(
        v.PlaybackState.snapshot.gen,
        `${label}.PlaybackState.snapshot.gen`,
      );
      assertNullableString(
        v.PlaybackState.snapshot.media_id,
        `${label}.PlaybackState.snapshot.media_id`,
      );
      assertNonNegInt(
        v.PlaybackState.snapshot.position_sec,
        `${label}.PlaybackState.snapshot.position_sec`,
      );
      break;
    case "AudioState":
      assertExactKeys(
        v.AudioState,
        ["state_rev", "snapshot"],
        `${label}.AudioState`,
      );
      assertNonNegInt(v.AudioState.state_rev, `${label}.AudioState.state_rev`);
      assertExactKeys(
        v.AudioState.snapshot,
        ["volume_pct", "muted", "active_route", "is_fallback"],
        `${label}.AudioState.snapshot`,
      );
      assertU8(
        v.AudioState.snapshot.volume_pct,
        `${label}.AudioState.snapshot.volume_pct`,
      );
      assertBool(
        v.AudioState.snapshot.muted,
        `${label}.AudioState.snapshot.muted`,
      );
      validateAudioRoute(
        v.AudioState.snapshot.active_route,
        `${label}.AudioState.snapshot.active_route`,
      );
      assertBool(
        v.AudioState.snapshot.is_fallback,
        `${label}.AudioState.snapshot.is_fallback`,
      );
      break;
    case "HardwareKey":
      assertEnumString(v.HardwareKey, KEY_CODES, `${label}.HardwareKey`);
      break;
    default:
      assert.fail(`${label} has unknown CoreEvent variant: ${tag}`);
  }
}

function validateProviderError(v, label) {
  const tag = assertSingleVariantTag(v, label);
  switch (tag) {
    case "DrmUnsupported":
      assertExactKeys(v.DrmUnsupported, ["scheme"], `${label}.DrmUnsupported`);
      assertEnumString(
        v.DrmUnsupported.scheme,
        DRM_SCHEMES,
        `${label}.DrmUnsupported.scheme`,
      );
      break;
    case "AuthRequired":
      assertExactKeys(v.AuthRequired, ["provider"], `${label}.AuthRequired`);
      assertString(
        v.AuthRequired.provider,
        `${label}.AuthRequired.provider`,
      );
      break;
    case "VaultLocked":
      assertExactKeys(v.VaultLocked, ["provider"], `${label}.VaultLocked`);
      assertString(v.VaultLocked.provider, `${label}.VaultLocked.provider`);
      break;
    case "RateLimited":
      assertExactKeys(
        v.RateLimited,
        ["retry_after_sec"],
        `${label}.RateLimited`,
      );
      assertNullableNonNegInt(
        v.RateLimited.retry_after_sec,
        `${label}.RateLimited.retry_after_sec`,
      );
      break;
    case "Network":
      assertExactKeys(v.Network, ["message"], `${label}.Network`);
      assertString(v.Network.message, `${label}.Network.message`);
      break;
    case "NotFound":
      assertExactKeys(v.NotFound, ["resource"], `${label}.NotFound`);
      assertString(v.NotFound.resource, `${label}.NotFound.resource`);
      break;
    default:
      assert.fail(`${label} has unknown ProviderError variant: ${tag}`);
  }
}

function validateMediaItem(v, label) {
  assertExactKeys(
    v,
    [
      "id",
      "provider",
      "kind",
      "title",
      "category",
      "poster_asset",
      "duration_sec",
      "drm_scheme",
    ],
    label,
  );
  assertString(v.id, `${label}.id`);
  assertString(v.provider, `${label}.provider`);
  assertEnumString(v.kind, MEDIA_KINDS, `${label}.kind`);
  assertString(v.title, `${label}.title`);
  assertNullableString(v.category, `${label}.category`);
  assertNullableString(v.poster_asset, `${label}.poster_asset`);
  assertNullableNonNegInt(v.duration_sec, `${label}.duration_sec`);
  assertEnumString(v.drm_scheme, DRM_SCHEMES, `${label}.drm_scheme`);
}

function loadFixture(name) {
  const full = path.join(FIXTURES_DIR, name);
  assert.ok(fs.existsSync(full), `Missing golden fixture file: ${full}`);
  const raw = fs.readFileSync(full, "utf8");
  const parsed = JSON.parse(raw);
  return { full, raw, parsed };
}

function validateSingleOrArray(parsed, validator, label) {
  if (Array.isArray(parsed)) {
    assert.ok(parsed.length > 0, `${label} array fixture must be non-empty`);
    parsed.forEach((item, idx) => validator(item, `${label}[${idx}]`));
  } else {
    validator(parsed, label);
  }
}

function assertAllStringsRedacted(value, label) {
  if (typeof value === "string") {
    assert.equal(
      value,
      "[REDACTED]",
      `${label} must redact secret strings as "[REDACTED]", got ${JSON.stringify(value)}`,
    );
  } else if (Array.isArray(value)) {
    value.forEach((item, i) =>
      assertAllStringsRedacted(item, `${label}[${i}]`),
    );
  } else if (isPlainObject(value)) {
    for (const [k, v] of Object.entries(value)) {
      assertAllStringsRedacted(v, `${label}.${k}`);
    }
  }
}

test("TypeScript contract definitions export all required types and KERNEL_PROTOCOL_VERSION = 1", () => {
  const sources = readAllTsSources();
  const combined = sources.map((s) => s.content).join("\n");

  for (const name of REQUIRED_EXPORTED_TYPES) {
    const exportRe = new RegExp(
      `export\\s+(?:type|interface|enum)\\s+${name}\\b`,
    );
    assert.match(
      combined,
      exportRe,
      `Expected exported TypeScript type/interface/enum "${name}" under ${SRC_DIR}`,
    );
  }

  assert.match(
    combined,
    /export\s+const\s+KERNEL_PROTOCOL_VERSION(?:\s*:\s*\w+)?\s*=\s*1(?:\s+as\s+const)?\s*;/,
    "Expected exported constant KERNEL_PROTOCOL_VERSION = 1",
  );
});

test("DrawOp has exact 6 variants, no GlyphRun, no has_visible_osd, and AudioControlCmd has no expected_gen", () => {
  const sources = readAllTsSources();
  const combined = sources.map((s) => s.content).join("\n");

  const drawOpBody = extractTypeAliasBody(combined, "DrawOp");
  assert.ok(drawOpBody, "Expected exported type DrawOp definition");
  const variants = splitTopLevelUnion(drawOpBody);
  assert.equal(
    variants.length,
    6,
    `Expected DrawOp to have exactly 6 union variants, found ${variants.length}: ${drawOpBody}`,
  );
  for (const v of DRAW_OP_VARIANTS) {
    assert.match(
      drawOpBody,
      new RegExp(`["']?${v}["']?`),
      `Expected DrawOp variant "${v}"`,
    );
  }

  assert.ok(
    !/\bGlyphRun\b/.test(combined),
    "GlyphRun must not appear in contracts-ts TypeScript definitions",
  );
  assert.ok(
    !/\bhas_visible_osd\b/.test(combined),
    "has_visible_osd must not appear in contracts-ts TypeScript definitions",
  );

  const audioCmdBody = extractTypeAliasBody(combined, "AudioControlCmd");
  assert.ok(audioCmdBody, "Expected exported type AudioControlCmd definition");
  assert.ok(
    !/\bexpected_gen\b/.test(audioCmdBody),
    "AudioControlCmd must not contain expected_gen",
  );
  for (const variant of ["SetVolume", "SetMute", "SelectDevice"]) {
    assert.match(
      audioCmdBody,
      new RegExp(`["']?${variant}["']?`),
      `Expected AudioControlCmd variant "${variant}"`,
    );
  }
});

test("Golden JSON fixtures exist and match exact v2/crates/contracts serde schemas", () => {
  assert.ok(
    fs.existsSync(FIXTURES_DIR),
    `Expected fixtures directory at ${FIXTURES_DIR}`,
  );

  for (const name of REQUIRED_FIXTURES) {
    const full = path.join(FIXTURES_DIR, name);
    assert.ok(fs.existsSync(full), `Missing required fixture: ${name}`);
  }

  const uiFrame = loadFixture("ui_frame.json");
  assert.ok(
    !uiFrame.raw.includes("GlyphRun"),
    "ui_frame.json must not contain GlyphRun",
  );
  assert.ok(
    !uiFrame.raw.includes("has_visible_osd"),
    "ui_frame.json must not contain has_visible_osd",
  );
  validateSingleOrArray(uiFrame.parsed, validateUiFrame, "ui_frame.json");

  const osEvent = loadFixture("os_event.json");
  validateSingleOrArray(osEvent.parsed, validateOsEvent, "os_event.json");

  const clientCmd = loadFixture("client_command.json");
  validateSingleOrArray(
    clientCmd.parsed,
    validateClientCommand,
    "client_command.json",
  );

  const coreEvent = loadFixture("core_event.json");
  validateSingleOrArray(coreEvent.parsed, validateCoreEvent, "core_event.json");

  const providerErr = loadFixture("provider_error.json");
  validateSingleOrArray(
    providerErr.parsed,
    validateProviderError,
    "provider_error.json",
  );

  const mediaItem = loadFixture("media_item.json");
  validateSingleOrArray(mediaItem.parsed, validateMediaItem, "media_item.json");
});

test("SecretValue fixture (if present) is redacted and never contains raw secrets", () => {
  const secretFiles = listFilesRecursive(FIXTURES_DIR, (f) =>
    path.basename(f).toLowerCase().includes("secret"),
  );
  for (const file of secretFiles) {
    const parsed = JSON.parse(fs.readFileSync(file, "utf8"));
    assertAllStringsRedacted(parsed, path.basename(file));
  }
});

test("contracts-ts contains zero legacy zephyr- prefix and zero backdrop-filter or blur(", () => {
  const scanTargets = [
    path.join(PKG_ROOT, "package.json"),
    ...listFilesRecursive(SRC_DIR),
    ...listFilesRecursive(FIXTURES_DIR),
  ].filter((f) => fs.existsSync(f));

  assert.ok(scanTargets.length > 0, "Expected files to scan in contracts-ts");

  for (const file of scanTargets) {
    const text = fs.readFileSync(file, "utf8");
    const rel = path.relative(PKG_ROOT, file);
    assert.ok(
      !text.includes("zephyr-"),
      `Forbidden "zephyr-" prefix found in ${rel}`,
    );
    assert.ok(
      !/backdrop-filter/i.test(text),
      `Forbidden "backdrop-filter" found in ${rel}`,
    );
    assert.ok(!/blur\s*\(/i.test(text), `Forbidden "blur(" found in ${rel}`);
  }
});
