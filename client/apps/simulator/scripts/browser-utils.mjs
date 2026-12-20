import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { chromium } from 'playwright-core';

const SYSTEM_CHROME_CANDIDATES = {
  win32: [
    process.env.PROGRAMFILES && path.join(process.env.PROGRAMFILES, 'Google', 'Chrome', 'Application', 'chrome.exe'),
    process.env['PROGRAMFILES(X86)'] &&
      path.join(process.env['PROGRAMFILES(X86)'], 'Google', 'Chrome', 'Application', 'chrome.exe'),
    process.env.LOCALAPPDATA && path.join(process.env.LOCALAPPDATA, 'Google', 'Chrome', 'Application', 'chrome.exe'),
    process.env.PROGRAMFILES && path.join(process.env.PROGRAMFILES, 'Microsoft', 'Edge', 'Application', 'msedge.exe'),
  ],
  darwin: [
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Chromium.app/Contents/MacOS/Chromium',
  ],
  linux: [
    '/usr/bin/google-chrome',
    '/usr/bin/google-chrome-stable',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
  ],
};

export function parseBrowserArgs(argv, simulatorDir, defaultScreenshotsRelPath) {
  let screenshotsDir = null;
  let explicitChromePath = null;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--screenshots-dir' && argv[i + 1]) {
      screenshotsDir = path.resolve(argv[i + 1]);
      i += 1;
    } else if (arg === '--save-screenshots') {
      screenshotsDir = path.resolve(simulatorDir, defaultScreenshotsRelPath);
    } else if (arg === '--chrome-path' && argv[i + 1]) {
      explicitChromePath = argv[i + 1];
      i += 1;
    }
  }
  return { screenshotsDir, explicitChromePath };
}

/**
 * Resolve a Chromium/Chrome binary cross-platform:
 * 1. Explicit `--chrome-path` CLI flag
 * 2. `CHROME_PATH` or `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH` env var
 * 3. Playwright's managed Chromium binary (`chromium.executablePath()`)
 * 4. Standard OS-specific Chrome/Chromium install locations
 */
export function resolveChromeExecutable(explicitChromePath) {
  const configured =
    explicitChromePath ||
    process.env.CHROME_PATH ||
    process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH;

  if (configured) {
    if (!fs.existsSync(configured)) {
      throw new Error(`Configured Chrome executable not found at: ${configured}`);
    }
    return configured;
  }

  try {
    const playwrightPath = chromium.executablePath();
    if (playwrightPath && fs.existsSync(playwrightPath)) {
      return playwrightPath;
    }
  } catch {
    // playwright-core may not have a downloaded browser; fall back to system paths
  }

  const platformCandidates = SYSTEM_CHROME_CANDIDATES[process.platform] || [];
  for (const candidate of platformCandidates) {
    if (candidate && fs.existsSync(candidate)) {
      return candidate;
    }
  }

  throw new Error(
    'No Chrome/Chromium executable found. Set CHROME_PATH or PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH, pass --chrome-path, or install Playwright Chromium.'
  );
}

export function findFreePort() {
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

export async function waitForHttpReady(url, timeoutMs = 15000) {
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

export function startPreviewServer(simulatorDir, viteBin, port) {
  const proc = spawn(
    process.execPath,
    [viteBin, 'preview', '--port', String(port), '--host', '127.0.0.1', '--strictPort'],
    {
      cwd: simulatorDir,
      stdio: ['ignore', 'pipe', 'pipe'],
    }
  );
  let stderr = '';
  proc.stderr.on('data', (chunk) => {
    stderr += chunk.toString();
  });
  return {
    proc,
    getStderr: () => stderr,
  };
}

export async function sampleCanvasSignature(page) {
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
