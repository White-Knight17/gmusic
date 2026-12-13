import { existsSync } from 'node:fs';
import { defineConfig } from '@playwright/test';

/**
 * e2e against the Angular dev server with the Tauri IPC stubbed in the page.
 * The real shell calls Tauri commands at startup, so the spec installs a fake
 * `__TAURI_INTERNALS__` before the app boots (see e2e/shell.spec.ts).
 */
/** Whichever Chromium-family browser this machine has (brave here, none of the
 * others), so the suite can start at all. */
const CHROMIUM = [
  '/usr/bin/chromium-browser',
  '/usr/bin/chromium',
  '/usr/bin/google-chrome-stable',
  '/usr/bin/brave-browser',
].find((path) => existsSync(path));

export default defineConfig({
  testDir: './e2e',
  timeout: 30_000,
  // Tests are independent (each one boots the app with its own mocked IPC), so
  // they can run in parallel. The suite was serialized and that was the slowest
  // part of the loop; the perf spec only asserts structural bounds, not timings,
  // so sharing the CPU with other workers is safe.
  fullyParallel: true,
  workers: 3,
  reporter: [['list']],
  use: {
    baseURL: 'http://127.0.0.1:1420',
    launchOptions: {
      ...(CHROMIUM ? { executablePath: CHROMIUM } : {}),
      args: ['--no-sandbox', '--disable-dev-shm-usage'],
    },
  },
  webServer: {
    command: 'npm run start',
    url: 'http://127.0.0.1:1420',
    reuseExistingServer: true,
    timeout: 120_000,
  },
});
