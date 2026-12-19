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
      screenshotsDir = path.resolve(simulatorDir, 'test-results/visual-audit');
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
      // retry until preview server listens
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Timed out waiting for Vite preview server at ${url}`);
}

async function inspectTvCanvas(page) {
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

    let nonZeroSamples = 0;
    let hash = 2166136261;
    for (let i = 0; i < data.length; i += 64) {
      const r = data[i];
      const g = data[i + 1];
      const b = data[i + 2];
      const a = data[i + 3];
      if (a > 0 && (r > 0 || g > 0 || b > 0)) {
        nonZeroSamples += 1;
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

    // Check 1080p overscan safe-area outer margin bands (64px H / 48px V,
    // allowing 8px inside the edge for FocusFrame 4px border + 1.05x focus scale)
    const safeLeft = 56;
    const safeRight = width - 56;
    const safeTop = 40;
    const safeBottom = height - 40;
    let maxMarginBrightness = 0;
    let brightMarginPixels = 0;

    for (let y = 0; y < height; y += 2) {
      const inVerticalMargin = y < safeTop || y >= safeBottom;
      for (let x = 0; x < width; x += 2) {
        if (!inVerticalMargin && x >= safeLeft && x < safeRight) {
          continue;
        }
        const idx = (y * width + x) * 4;
        const lum = Math.max(data[idx], data[idx + 1], data[idx + 2]);
        if (lum > maxMarginBrightness) {
          maxMarginBrightness = lum;
        }
        if (lum > 70 && data[idx + 3] > 20) {
          brightMarginPixels += 1;
        }
      }
    }

    return {
      width,
      height,
      nonZeroSamples,
      hash: hash >>> 0,
      maxMarginBrightness,
      brightMarginPixels,
    };
  });
}

async function sendTvKeys(page, keys, delayMs = 180) {
  for (const key of keys) {
    await page.keyboard.press(key);
    await page.waitForTimeout(delayMs);
  }
}

async function captureTvShot(page, screenshotsDir, filename, seenHashes, label) {
  const stats = await inspectTvCanvas(page);
  assert.equal(stats.width, 1920, `${label}: canvas width must be 1920`);
  assert.equal(stats.height, 1080, `${label}: canvas height must be 1080`);
  assert.ok(stats.nonZeroSamples > 1000, `${label}: canvas must render non-blank pixels`);
  assert.equal(
    stats.brightMarginPixels,
    0,
    `${label}: detected ${stats.brightMarginPixels} bright pixels (max=${stats.maxMarginBrightness}) in 1080p overscan margin`
  );
  assert.ok(
    !seenHashes.has(stats.hash),
    `${label}: canvas hash ${stats.hash} duplicated previous screen (${seenHashes.get(stats.hash)})`
  );
  seenHashes.set(stats.hash, label);

  if (screenshotsDir && filename) {
    const bezel = page.locator('[data-testid="sim-tv-bezel"]');
    await bezel.screenshot({ path: path.join(screenshotsDir, filename) });
  }
  return stats;
}

async function auditMobileLayout(page, label, failures) {
  const metrics = await page.evaluate(() => {
    const docOverflow = document.documentElement.scrollWidth - window.innerWidth;
    const prRoot = document.querySelector('[data-testid="phone-remote-app"]');
    const prRootOverflow = prRoot ? prRoot.scrollWidth - prRoot.clientWidth : 0;

    const gridSelectors = [
      '.pr-tab-grid--3col',
      '.pr-tab-grid--wrap',
      '.pr-chip-grid',
      '.pr-touchbar__chips--grid',
    ];
    const gridChecks = [];
    for (const sel of gridSelectors) {
      for (const el of document.querySelectorAll(sel)) {
        const rect = el.getBoundingClientRect();
        gridChecks.push({
          selector: sel,
          scrollWidth: el.scrollWidth,
          clientWidth: el.clientWidth,
          width: Math.round(rect.width),
          height: Math.round(rect.height),
        });
      }
    }

    const controlChecks = [];
    const controlSelectors = [
      '.pr-tab-grid--3col button',
      '.pr-tab-grid--wrap button',
      '.pr-chip-grid button',
      '.pr-touchbar__chips--grid button',
      '.pr-status-card__action',
      '.pr-lang-trigger',
      '.pr-lang-option',
      '.pr-seg-btn',
      '.pr-pill-btn',
      '.pr-speed-btn',
    ];
    for (const sel of controlSelectors) {
      for (const el of document.querySelectorAll(sel)) {
        const rect = el.getBoundingClientRect();
        if (rect.width === 0 && rect.height === 0) continue;
        controlChecks.push({
          selector: sel,
          text: (el.textContent || '').trim().slice(0, 40),
          scrollWidth: el.scrollWidth,
          clientWidth: el.clientWidth,
          width: Math.round(rect.width),
          height: Math.round(rect.height),
        });
      }
    }

    return {
      innerWidth: window.innerWidth,
      docScrollWidth: document.documentElement.scrollWidth,
      docOverflow,
      prRootOverflow,
      gridChecks,
      controlChecks,
    };
  });

  if (metrics.docScrollWidth > metrics.innerWidth) {
    failures.push(
      `${label}: document scrollWidth (${metrics.docScrollWidth}) > innerWidth (${metrics.innerWidth})`
    );
  }
  if (metrics.prRootOverflow > 2) {
    failures.push(
      `${label}: phone-remote-app horizontal overflow=${metrics.prRootOverflow}`
    );
  }
  for (const grid of metrics.gridChecks) {
    if (grid.scrollWidth > grid.clientWidth + 2) {
      failures.push(
        `${label}: grid ${grid.selector} overflow (${grid.scrollWidth} > ${grid.clientWidth})`
      );
    }
    if (grid.width <= 0 || grid.height <= 0) {
      failures.push(`${label}: grid ${grid.selector} has zero bounds`);
    }
  }
  for (const ctrl of metrics.controlChecks) {
    if (ctrl.width < 30 || ctrl.height < 36) {
      failures.push(
        `${label}: control "${ctrl.text}" (${ctrl.selector}) too small: ${ctrl.width}x${ctrl.height}`
      );
    }
    if (ctrl.scrollWidth > ctrl.clientWidth + 2) {
      failures.push(
        `${label}: control "${ctrl.text}" (${ctrl.selector}) clipped: ${ctrl.scrollWidth} > ${ctrl.clientWidth}`
      );
    }
  }
  return metrics;
}

async function runTvAudit(browser, baseUrl, screenshotsDir) {
  const context = await browser.newContext({
    viewport: { width: 1920, height: 1080 },
  });
  const page = await context.newPage();
  const consoleErrors = [];
  const pageErrors = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error') consoleErrors.push(msg.text());
  });
  page.on('pageerror', (err) => {
    pageErrors.push(String(err));
  });

  await page.goto(`${baseUrl}/?view=tv&demo=1`, { waitUntil: 'networkidle' });
  await page.waitForSelector('[data-testid="tv-canvas"]');
  await page.waitForTimeout(350);

  const seenHashes = new Map();

  // 1. Home
  await captureTvShot(page, screenshotsDir, 'home.png', seenHashes, 'TV Home');

  // 2. SWEET.TV Channels (OK on app_sweettv)
  await sendTvKeys(page, ['Enter'], 280);
  await captureTvShot(
    page,
    screenshotsDir,
    'sweettv-channels.png',
    seenHashes,
    'TV SWEET.TV Channels'
  );

  // 3. SWEET.TV Guide from header (Up -> chips, Up -> header[0], Right x3 -> header[3] Guide, Enter)
  await sendTvKeys(
    page,
    ['ArrowUp', 'ArrowUp', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'Enter'],
    200
  );
  await captureTvShot(
    page,
    screenshotsDir,
    'sweettv-guide.png',
    seenHashes,
    'TV SWEET.TV Guide (Header CTA)'
  );
  await sendTvKeys(page, ['Escape'], 220);

  // 4. SWEET.TV Movies (Escape -> rail[6], Up -> rail[5] movies, Enter)
  await sendTvKeys(page, ['Escape', 'ArrowUp', 'Enter'], 320);
  await captureTvShot(
    page,
    screenshotsDir,
    'sweettv-movies.png',
    seenHashes,
    'TV SWEET.TV Movies'
  );

  // 5. Verify PlayerOsd Guide button (Home -> SWEET.TV -> Channel 1 Play -> PlayerOsd speed[6] Guide)
  await sendTvKeys(page, ['Home', 'Enter', 'Enter'], 280);
  await sendTvKeys(
    page,
    ['ArrowDown', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'ArrowRight'],
    140
  );
  const osdStats = await inspectTvCanvas(page);
  await sendTvKeys(page, ['Enter'], 260);
  const guideFromOsdStats = await inspectTvCanvas(page);
  assert.notEqual(
    guideFromOsdStats.hash,
    osdStats.hash,
    'PlayerOsd Guide button must open Guide modal'
  );
  assert.equal(
    guideFromOsdStats.brightMarginPixels,
    0,
    'Guide opened from PlayerOsd must stay inside 1080p safe margins'
  );
  await sendTvKeys(page, ['Home'], 250);

  // 6. YouTube (Home -> Right to app_youtube -> Enter)
  await sendTvKeys(page, ['ArrowRight', 'Enter'], 350);
  await captureTvShot(page, screenshotsDir, 'youtube.png', seenHashes, 'TV YouTube');
  await sendTvKeys(page, ['Home'], 250);

  // 7. Settings + 28-Language Picker (Left -> home_drawer[0], Down x3 -> drawer_settings, Enter)
  await sendTvKeys(page, ['ArrowLeft', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'Enter'], 250);
  await captureTvShot(page, screenshotsDir, 'settings.png', seenHashes, 'TV Settings');

  // Open 28-language picker (modalIndex 0 -> Enter)
  await sendTvKeys(page, ['Enter'], 250);
  await captureTvShot(
    page,
    screenshotsDir,
    'settings-languages.png',
    seenHashes,
    'TV Settings Language Picker'
  );
  await sendTvKeys(page, ['Escape', 'Escape'], 200);

  assert.deepEqual(consoleErrors, [], `TV console.error: ${consoleErrors.join('; ')}`);
  assert.deepEqual(pageErrors, [], `TV pageerror: ${pageErrors.join('; ')}`);
  await context.close();
}

async function runMobileAudit(browser, baseUrl, screenshotsDir) {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
  });
  const page = await context.newPage();
  const consoleErrors = [];
  const pageErrors = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error') consoleErrors.push(msg.text());
  });
  page.on('pageerror', (err) => {
    pageErrors.push(String(err));
  });

  await page.goto(`${baseUrl}/?view=remote&demo=1`, { waitUntil: 'networkidle' });
  await page.waitForSelector('[data-testid="phone-remote-app"]');
  await page.waitForSelector('[data-testid="watch-tab"]');
  await page.waitForTimeout(250);

  const failures = [];

  // 1. Watch tab: SWEET.TV section & channel grids
  const sweetGridCount = await page.locator('[data-testid="sweettv-section-grid"] button').count();
  assert.equal(sweetGridCount, 6, 'SWEET.TV section grid must render 6 buttons');
  await auditMobileLayout(page, 'Mobile Watch (SWEET.TV)', failures);

  // Verify YouTube Watch tab grid as well
  await page.click('[data-testid="source-youtube-btn"]');
  await page.waitForSelector('[data-testid="yt-section-grid"]');
  await page.waitForTimeout(250);
  const ytGridCount = await page.locator('[data-testid="yt-section-grid"] button').count();
  assert.equal(ytGridCount, 7, 'YouTube section grid must render 7 buttons');
  await auditMobileLayout(page, 'Mobile Watch (YouTube)', failures);

  // Switch back to SWEET.TV for Watch screenshot
  await page.click('[data-testid="source-sweettv-btn"]');
  await page.waitForSelector('[data-testid="sweettv-section-grid"]');
  await page.waitForTimeout(200);
  if (screenshotsDir) {
    await page.screenshot({ path: path.join(screenshotsDir, 'remote-watch.png') });
  }

  // 2. Remote tab + contextual touchbar grid
  await page.click('[data-testid="sweettv-sec-movies"]');
  await page.waitForTimeout(250);
  await page.click('[data-testid="nav-tab-remote"]');
  await page.waitForSelector('[data-testid="remote-tab"]');
  await page.waitForSelector('[data-testid="touchbar-chips-grid"]');
  await page.waitForTimeout(200);
  await auditMobileLayout(page, 'Mobile Remote Tab', failures);
  if (screenshotsDir) {
    await page.screenshot({ path: path.join(screenshotsDir, 'remote-tab.png') });
  }

  // 3. Settings tab: no Web Apps, status cards, TV Power, 28-language selector expanded
  await page.click('[data-testid="nav-tab-settings"]');
  await page.waitForSelector('[data-testid="settings-tab"]');
  await page.waitForTimeout(200);

  const settingsText = (await page.textContent('[data-testid="settings-tab"]')) || '';
  assert.ok(!settingsText.includes('Web Apps'), 'Settings must omit Web Apps');
  assert.ok(!settingsText.includes('Веб-приложения'), 'Settings must omit Веб-приложения');
  assert.equal(
    await page.locator('[data-testid^="launch-webapp-"]').count(),
    0,
    'Settings must not render launch-webapp buttons'
  );
  await page.waitForSelector('[data-testid="status-card-sweettv"]');
  await page.waitForSelector('[data-testid="status-card-youtube"]');
  await page.waitForSelector('[data-testid="status-card-yt-keys"]');
  await page.waitForSelector('[data-testid="cec-state-badge"]');
  await page.waitForSelector('[data-testid="cec-wake-btn"]');
  await page.waitForSelector('[data-testid="cec-standby-btn"]');

  await page.click('[data-testid="language-selector-trigger"]');
  await page.waitForSelector('[data-testid="language-picker-list"]');
  await page.locator('[data-testid="language-picker-list"]').scrollIntoViewIfNeeded();
  const langCount = await page.locator('[data-testid^="lang-btn-"]').count();
  assert.ok(langCount >= 25, `Expected >= 25 languages, got ${langCount}`);
  await page.waitForTimeout(180);
  await auditMobileLayout(page, 'Mobile Settings (Language Picker Expanded)', failures);
  if (screenshotsDir) {
    await page.screenshot({ path: path.join(screenshotsDir, 'remote-settings.png') });
  }

  // 4. NowPlayingSheet
  await page.click('[data-testid="compact-nowbar"]');
  await page.waitForSelector('[data-testid="now-playing-sheet"]');
  await page.waitForTimeout(200);
  await auditMobileLayout(page, 'Mobile NowPlayingSheet', failures);
  if (screenshotsDir) {
    await page.screenshot({ path: path.join(screenshotsDir, 'remote-nowplaying.png') });
  }

  assert.deepEqual(consoleErrors, [], `Mobile console.error: ${consoleErrors.join('; ')}`);
  assert.deepEqual(pageErrors, [], `Mobile pageerror: ${pageErrors.join('; ')}`);
  assert.equal(failures.length, 0, `Mobile layout audit failed:\n- ${failures.join('\n- ')}`);
  await context.close();
}

async function main() {
  const { screenshotsDir, chromePath } = parseArgs(process.argv.slice(2));
  if (!fs.existsSync(chromePath)) {
    throw new Error(`Chrome executable not found at: ${chromePath}`);
  }
  if (!fs.existsSync(path.resolve(simulatorDir, 'dist/index.html'))) {
    throw new Error('apps/simulator/dist/index.html missing — run build before visual-audit.mjs');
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

  let browser = null;
  try {
    await waitForHttpReady(`${baseUrl}/`);
    browser = await chromium.launch({
      executablePath: chromePath,
      headless: true,
      args: ['--no-sandbox', '--disable-gpu'],
    });

    await runTvAudit(browser, baseUrl, screenshotsDir);
    await runMobileAudit(browser, baseUrl, screenshotsDir);

    console.log('Visual audit PASSED (1920x1080 TV screens + 390x844 phone-remote views)');
  } finally {
    if (browser) {
      await browser.close();
    }
    serverProc.kill('SIGTERM');
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
