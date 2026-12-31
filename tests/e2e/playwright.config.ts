import { defineConfig } from '@playwright/test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

/**
 * 优先查找 Linux 容器下最稳定的 `chromium_headless_shell-*` 二进制，
 * 避免完整版 Chromium 在无完整沙箱/DBus 的容器环境中触发 SIGTRAP。
 */
export function findLocalChromium(): string | undefined {
  const cacheDir = path.join(os.homedir(), '.cache', 'ms-playwright');
  if (!fs.existsSync(cacheDir)) return undefined;

  const entries = fs.readdirSync(cacheDir).sort().reverse();
  const headlessDirs = entries.filter((d) => d.startsWith('chromium_headless_shell-'));
  for (const dir of headlessDirs) {
    const candidates = [
      path.join(cacheDir, dir, 'chrome-linux', 'headless_shell'),
      path.join(cacheDir, dir, 'chrome-headless-shell-linux64', 'chrome-headless-shell'),
    ];
    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) return candidate;
    }
  }

  const fullDirs = entries.filter((d) => d.startsWith('chromium-'));
  for (const dir of fullDirs) {
    const candidates = [
      path.join(cacheDir, dir, 'chrome-linux', 'chrome'),
      path.join(cacheDir, dir, 'chrome-linux64', 'chrome'),
    ];
    for (const candidate of candidates) {
      if (fs.existsSync(candidate)) return candidate;
    }
  }

  return undefined;
}

const executablePath = process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH?.trim() || findLocalChromium();
const baseURL = process.env.TIEBA_PRIME_E2E_URL || 'http://127.0.0.1:18799';

export default defineConfig({
  testDir: './specs',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  workers: Number(process.env.E2E_WORKERS || 4),
  retries: 0,
  timeout: 30_000,
  expect: {
    timeout: 8_000,
  },
  reporter: [
    ['list'],
    ['json', { outputFile: 'artifacts/results.json' }],
  ],
  outputDir: 'artifacts/test-results',
  use: {
    baseURL,
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    video: 'off',
    actionTimeout: 8_000,
    navigationTimeout: 12_000,
    launchOptions: {
      ...(executablePath ? { executablePath } : {}),
      args: [
        '--no-sandbox',
        '--disable-dev-shm-usage',
        '--disable-gpu-sandbox',
      ],
    },
  },
  projects: [
    {
      name: 'desktop-light',
      testIgnore: /electron\.spec\.ts/,
      use: {
        viewport: { width: 1440, height: 900 },
        colorScheme: 'light',
      },
    },
    {
      name: 'desktop-dark',
      testMatch: /visual_matrix\.spec\.ts/,
      use: {
        viewport: { width: 1440, height: 900 },
        colorScheme: 'dark',
      },
    },
    {
      name: 'compact-1024',
      testMatch: /visual_matrix\.spec\.ts/,
      use: {
        viewport: { width: 1024, height: 768 },
        colorScheme: 'light',
      },
    },
    {
      name: 'mobile-light',
      testMatch: /(route_graph|visual_matrix|controls_audit)\.spec\.ts/,
      use: {
        viewport: { width: 390, height: 844 },
        isMobile: true,
        hasTouch: true,
        colorScheme: 'light',
      },
    },
    {
      name: 'mobile-dark',
      testMatch: /visual_matrix\.spec\.ts/,
      use: {
        viewport: { width: 390, height: 844 },
        isMobile: true,
        hasTouch: true,
        colorScheme: 'dark',
      },
    },
    {
      name: 'electron',
      testMatch: /electron\.spec\.ts/,
    },
  ],
});
