import test from "node:test";
import assert from "node:assert/strict";

const ENTRY_URL = new URL("../src/index.ts", import.meta.url);

test("renderRemoteHtml exports full dark-glass Phone Remote UI controls and sections", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.renderRemoteHtml, "function");

  const html = mod.renderRemoteHtml();
  assert.equal(typeof html, "string");
  assert.match(html, /<!DOCTYPE html>/i);
  assert.match(html, /backdrop-filter:\s*blur\(/i);

  // D-Pad controls
  for (const key of ["Up", "Down", "Left", "Right", "Select"]) {
    assert.match(
      html,
      new RegExp(`data-key="${key}"`),
      `Expected D-Pad button for ${key}`,
    );
  }

  // Navigation controls
  for (const key of ["Back", "Home"]) {
    assert.match(
      html,
      new RegExp(`data-key="${key}"`),
      `Expected navigation button for ${key}`,
    );
  }

  // Playback controls
  assert.match(html, /Play/i);
  assert.match(html, /Pause/i);

  // Volume and Mute controls
  assert.match(html, /volume|vol/i);
  assert.match(html, /mute/i);

  // Search calling /api/v1/catalog/search
  assert.match(html, /search/i);
  assert.match(html, /\/api\/v1\/catalog\/search/);

  // Browse / EPG section
  assert.match(html, /browse|epg/i);
});

test("renderRemoteHtml avoids bespoke {key:...} framing and uses protocol v1 envelope", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.renderRemoteHtml, "function");

  const html = mod.renderRemoteHtml();
  assert.ok(
    !/JSON\.stringify\(\s*\{\s*key\b/.test(html),
    "Must not use bespoke JSON.stringify({ key }) framing",
  );
  assert.ok(
    !/"key"\s*:\s*"/.test(html),
    "Must not emit bespoke {\"key\":\"...\"} framing",
  );
  assert.match(html, /protocol/);
  assert.match(html, /payload/);
  assert.match(html, /HardwareKey/);
});

test("renderRemoteHtml renders DrmUnsupported toast and escapes HTML", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.renderRemoteHtml, "function");

  const html = mod.renderRemoteHtml({
    lastToast: {
      kind: "Error",
      message: "DrmUnsupported: Widevine <script>alert(1)</script>",
    },
  });

  assert.match(html, /toast/i);
  assert.match(html, /DrmUnsupported/);
  assert.match(html, /Widevine/);
  assert.ok(!html.includes("<script>alert(1)</script>"));
});

test("formatProviderErrorToast maps DrmUnsupported to an Error ToastNotification", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.formatProviderErrorToast, "function");

  const toast = mod.formatProviderErrorToast({
    DrmUnsupported: { scheme: "Widevine" },
  });

  assert.equal(toast.kind, "Error");
  assert.match(toast.message, /DRM/i);
  assert.match(toast.message, /Widevine/);
});

test("searchCatalog queries /api/v1/catalog/search with encoded query", async () => {
  const mod = await import(ENTRY_URL.href);
  assert.equal(typeof mod.searchCatalog, "function");

  const requested = [];
  const fakeFetch = async (url) => {
    requested.push(String(url));
    return {
      ok: true,
      status: 200,
      async json() {
        return [{ id: "m-1", title: "Blade Runner" }];
      },
    };
  };

  const results = await mod.searchCatalog("blade runner & co", fakeFetch);
  assert.equal(requested.length, 1);
  assert.match(requested[0], /^\/api\/v1\/catalog\/search\?q=blade%20runner%20%26%20co/);
  assert.deepEqual(results, [{ id: "m-1", title: "Blade Runner" }]);
});
