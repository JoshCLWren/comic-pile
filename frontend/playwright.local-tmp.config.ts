import { defineConfig, devices } from '@playwright/test'

// Temporary local config for running one spec against the dev stack with the
// system Chromium. Not committed.
export default defineConfig({
  testDir: './src/test',
  testMatch: 'series-mapping-partial-queue.spec.ts',
  timeout: 120 * 1000,
  workers: 1,
  reporter: [['list']],
  use: {
    ...devices['Desktop Chrome'],
    baseURL: 'http://localhost:5173',
    launchOptions: { executablePath: '/usr/bin/chromium', args: ['--no-sandbox'] },
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
})
