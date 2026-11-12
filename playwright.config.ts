import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './tests/browser',
  outputDir: `${process.env.TEMP ?? '/tmp'}/resonance-playwright`,
  // A fresh isolated server compiles its first route graph and optimizer cache at startup.
  workers: 4,
  timeout: 60_000,
  expect: { timeout: 30_000 },
  use: { baseURL: 'http://127.0.0.1:1422' },
  webServer: {
    command: 'node tools/frontend.mjs browser',
    url: 'http://127.0.0.1:1422',
    reuseExistingServer: false,
  },
});
