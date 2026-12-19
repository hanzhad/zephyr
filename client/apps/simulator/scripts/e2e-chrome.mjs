import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const simulatorDir = path.resolve(__dirname, '..');
const rootDir = path.resolve(simulatorDir, '../..');
const viteBin = path.resolve(rootDir, 'node_modules/vite/bin/vite.js');
const defaultChromePath = 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';

function parseArgs(argv) {
  let screenshotsDir = null;
  let chromePath = process.env.CHROME_PATH || defaultChromePath;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--screenshots-dir' && argv[i + 1]) {
      screenshotsDir = path.resolve(argv[i + 1]);
      i += 1;
    } else if (arg === '--save-screenshots') {
      screenshotsDir = path.resolve(simulatorDir, 'test-results');
    } else if (arg === '--chrome-path' && argv[i + 1]) {
      chromePath = argv[i + 1];
      i += 1;
    }
  }
  return { screenshotsDir, chromePath };
}

function findFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      const port = typeof addr === 'object' && addr ? addr.port : 4173;
      srv.close((err) => {
        if (err) reject(err);
        else resolve(port);
      });
    });
  });
}

async function waitForHttpReady(url, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {
      // retry until server listens
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Timed out waiting for Vite preview server at ${url}`);
}

async function sampleCanvasSignature(page) {
  return page.evaluate(() => {
    const canvas = document.querySelector('[data-testid="tv-canvas"]');
    if (!(canvas instanceof HTMLCanvasElement)) {
      throw new Error('tv-canvas element not found');
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      throw new Error('tv-canvas 2d context unavailable');
    }
    const { width, height } = canvas;
    const data = ctx.getImageData(0, 0, width, height).data;
    let nonZero = 0;
    let hash = 2166136261;
    // Sample every 16th pixel for fast, deterministic signature across the 1920x1080 frame
    for (let i = 0; i < data.length; i += 64) {
      const r = data[i];
      const g = data[i + 1];
      const b = data[i + 2];
      const a = data[i + 3];
      if (a > 0 && (r > 0 || g > 0 || b > 0)) {
        nonZero += 1;
      }
      hash ^= r;
      hash = Math.imul(hash, 16777619);
      hash ^= g;
      hash = Math.imul(hash, 16777619);
      hash ^= b;
      hash = Math.imul(hash, 16777619);
      hash ^= a;
      hash = Math.imul(hash, 16777619);
    }
    return {
      width,
      height,
      nonZeroSamples: nonZero,
      hash: hash >>> 0,
    };
  });
}

async function main() {
  const { screenshotsDir, chromePath } = parseArgs(process.argv.slice(2));
  if (!fs.existsSync(chromePath)) {
    throw new Error(`Chrome executable not found at: ${chromePath}`);
  }
  if (!fs.existsSync(path.resolve(simulatorDir, 'dist/index.html'))) {
    throw new Error('apps/simulator/dist/index.html missing — run build before e2e-chrome.mjs');
  }
  if (screenshotsDir) {
    fs.mkdirSync(screenshotsDir, { recursive: true });
  }

  const port = await findFreePort();
  const baseUrl = `http://127.0.0.1:${port}`;
  const serverProc = spawn(
    process.execPath,
    [viteBin, 'preview', '--port', String(port), '--host', '127.0.0.1', '--strictPort'],
    {
      cwd: simulatorDir,
      stdio: ['ignore', 'pipe', 'pipe'],
    }
  );

  let serverStderr = '';
  serverProc.stderr.on('data', (chunk) => {
    serverStderr += chunk.toString();
  });

  let browser = null;
  try {
    await waitForHttpReady(`${baseUrl}/`);
    browser = await chromium.launch({
      executablePath: chromePath,
      headless: true,
      args: ['--no-sandbox', '--disable-gpu'],
    });

    const context = await browser.newContext({
      viewport: { width: 1600, height: 960 },
    });

    // ------------------------------------------------------------------
    // 1. ?demo=1 Split-Screen E2E Verification
    // ------------------------------------------------------------------
    const demoPage = await context.newPage();
    const consoleErrors = [];
    const pageErrors = [];
    demoPage.on('console', (msg) => {
      if (msg.type() === 'error') {
        consoleErrors.push(msg.text());
      }
    });
    demoPage.on('pageerror', (err) => {
      pageErrors.push(String(err));
    });

    await demoPage.goto(`${baseUrl}/?demo=1`, { waitUntil: 'networkidle' });
    await demoPage.waitForSelector('[data-testid="tv-canvas"]');
    await demoPage.waitForSelector('[data-testid="header-status-pill"]');

    const modeText = await demoPage.textContent('[data-testid="sim-mode-badge"]');
    assert.equal(modeText?.trim(), 'DEMO');

    const initialSig = await sampleCanvasSignature(demoPage);
    assert.equal(initialSig.width, 1920, 'TV canvas width must be 1920');
    assert.equal(initialSig.height, 1080, 'TV canvas height must be 1080');
    assert.ok(initialSig.nonZeroSamples > 1000, 'TV canvas must render non-blank pixels');

    if (screenshotsDir) {
      await demoPage.screenshot({
        path: path.join(screenshotsDir, '01-split-home.png'),
      });
    }

    // Keyboard LRUD navigation
    await demoPage.keyboard.press('ArrowRight');
    await demoPage.waitForTimeout(180);
    const afterRightSig = await sampleCanvasSignature(demoPage);
    assert.notEqual(
      afterRightSig.hash,
      initialSig.hash,
      'ArrowRight must update TV canvas focus rendering'
    );

    await demoPage.keyboard.press('ArrowDown');
    await demoPage.waitForTimeout(180);
    await demoPage.keyboard.press('Enter');
    await demoPage.waitForTimeout(250);
    const afterEnterSig = await sampleCanvasSignature(demoPage);
    assert.notEqual(
      afterEnterSig.hash,
      afterRightSig.hash,
      'Enter must navigate into focused TV item/screen'
    );

    await demoPage.keyboard.press('Escape');
    await demoPage.waitForTimeout(250);

    // Phone Remote compact bar -> Now-Playing drawer -> seek + 2x speed
    await demoPage.click('[data-testid="compact-nowbar"]');
    await demoPage.waitForSelector('[data-testid="now-playing-sheet"]');

    await demoPage.click('[data-testid="seek-back-btn"]');
    await demoPage.waitForSelector('[data-testid="coalesced-seek-badge"]');
    await demoPage.waitForTimeout(800);

    await demoPage.click('[data-testid="speed-btn-2"]');
    await demoPage.waitForSelector('[data-testid="abr-720-badge"]');
    const speed2Class = await demoPage.getAttribute('[data-testid="speed-btn-2"]', 'class');
    assert.ok(speed2Class?.includes('pr-speed-btn--active'), '2x speed pill must be active');

    if (screenshotsDir) {
      await demoPage.screenshot({
        path: path.join(screenshotsDir, '02-now-playing-sheet.png'),
      });
    }

    await demoPage.click('[data-testid="player-close-btn"]');
    await demoPage.waitForSelector('[data-testid="now-playing-sheet"]', {
      state: 'detached',
    });

    // Switch to Remote tab -> Touchpad swipe (0x01) + Preview drawer (0x02 with drmMasked)
    await demoPage.click('[data-testid="nav-tab-remote"]');
    await demoPage.waitForSelector('[data-testid="remote-tab"]');
    await demoPage.click('[data-testid="mode-touchpad-btn"]');
    const padBox = await demoPage.locator('[data-testid="touchpad-surface"]').boundingBox();
    assert.ok(padBox, 'Touchpad surface must have bounding box');

    const beforeTouchSig = await sampleCanvasSignature(demoPage);
    await demoPage.mouse.move(padBox.x + padBox.width / 2, padBox.y + padBox.height / 2);
    await demoPage.mouse.down();
    await demoPage.mouse.move(padBox.x + padBox.width / 2 + 65, padBox.y + padBox.height / 2 - 40, {
      steps: 6,
    });
    await demoPage.mouse.up();
    await demoPage.waitForTimeout(180);

    const afterTouchSig = await sampleCanvasSignature(demoPage);
    assert.notEqual(
      afterTouchSig.hash,
      beforeTouchSig.hash,
      '0x01 touchpad swipe must draw virtual cursor overlay on TV canvas'
    );

    await demoPage.click('[data-testid="toggle-preview-btn"]');
    await demoPage.waitForSelector('[data-testid="preview-drawer"] img');
    await demoPage.waitForSelector('[data-testid="drm-shield-overlay"]');

    if (screenshotsDir) {
      await demoPage.screenshot({
        path: path.join(screenshotsDir, '03-remote-touchpad-preview.png'),
      });
    }

    // Language toggle: ru -> uk -> en -> ru
    await demoPage.click('[data-testid="sim-lang-uk"]');
    await demoPage.waitForTimeout(180);
    const ukPill = await demoPage.textContent('[data-testid="header-status-pill"]');
    assert.ok(
      ukPill?.includes('Грає:') || ukPill?.includes('Пауза:'),
      `Expected Ukrainian status pill, got: ${ukPill}`
    );

    await demoPage.click('[data-testid="sim-lang-en"]');
    await demoPage.waitForTimeout(180);
    const enPill = await demoPage.textContent('[data-testid="header-status-pill"]');
    assert.ok(
      enPill?.includes('Playing:') || enPill?.includes('Paused:'),
      `Expected English status pill, got: ${enPill}`
    );

    await demoPage.click('[data-testid="sim-lang-ru"]');
    await demoPage.waitForTimeout(180);
    const ruPill = await demoPage.textContent('[data-testid="header-status-pill"]');
    assert.ok(
      ruPill?.includes('Играет:') || ruPill?.includes('Пауза:'),
      `Expected Russian status pill, got: ${ruPill}`
    );

    // Simulate Error -> COMMAND_ERROR toast & txId rollback
    await demoPage.click('[data-testid="sim-fault-btn"]');
    await demoPage.click('[data-testid="compact-play-pause"]');
    await demoPage.waitForSelector('[data-testid="error-toast"]');
    const toastText = await demoPage.textContent('[data-testid="error-toast"]');
    assert.ok(
      toastText && toastText.includes('Injected mock fault'),
      `Expected COMMAND_ERROR toast, got: ${toastText}`
    );

    if (screenshotsDir) {
      await demoPage.click('[data-testid="scenario-airplay"]');
      await demoPage.waitForTimeout(180);
      await demoPage.screenshot({
        path: path.join(screenshotsDir, '04-airplay-cast.png'),
      });
      await demoPage.click('[data-testid="scenario-return-shell"]');
      await demoPage.waitForTimeout(180);
    }

    assert.deepEqual(consoleErrors, [], `Unexpected console.error in ?demo=1: ${consoleErrors.join('; ')}`);
    assert.deepEqual(pageErrors, [], `Unexpected pageerror in ?demo=1: ${pageErrors.join('; ')}`);
    await demoPage.close();

    // ------------------------------------------------------------------
    // 2. ?host=127.0.0.1:8080 Offline WebSocket Resilience Verification
    // ------------------------------------------------------------------
    const hostPage = await context.newPage();
    const hostPageErrors = [];
    hostPage.on('pageerror', (err) => {
      hostPageErrors.push(String(err));
    });

    await hostPage.goto(`${baseUrl}/?host=127.0.0.1:8080`, {
      waitUntil: 'domcontentloaded',
    });
    await hostPage.waitForSelector('[data-testid="sim-mode-badge"]');
    await hostPage.waitForSelector('[data-testid="sim-connection-banner"]');
    await hostPage.waitForSelector('[data-testid="tv-canvas"]');
    await hostPage.waitForSelector('[data-testid="phone-remote-app"]');
    await hostPage.waitForTimeout(400);

    const liveBadge = await hostPage.textContent('[data-testid="sim-mode-badge"]');
    assert.equal(liveBadge?.trim(), 'LIVE: 127.0.0.1:8080');
    assert.deepEqual(hostPageErrors, [], `Unexpected pageerror in ?host= mode: ${hostPageErrors.join('; ')}`);
    await hostPage.close();

    console.log('E2E Chrome verification PASSED (?demo=1 + ?host=127.0.0.1:8080)');
  } finally {
    if (browser) {
      await browser.close();
    }
    serverProc.kill('SIGTERM');
    if (serverStderr.trim().length > 0) {
      // Only surface unexpected server stderr if exit fails; normal shutdown can be quiet
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
