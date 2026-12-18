import { defineConfig, devices } from '@playwright/test'

const isCI = !!process.env.CI

export default defineConfig({
  testDir: './src/test',
  testMatch: '**/*.audit.ts',
  fullyParallel: false,
  forbidOnly: isCI,
  retries: 0,
  workers: 1,
  timeout: 6 * 60 * 1000,
  reporter: [['list']],
  // This config must never clean P0's sibling selection/evidence directory.
  outputDir: process.env.UI_AUDIT_PLAYWRIGHT_OUTPUT_DIR ?? 'test-results/ui-audit-playwright',
  use: {
    ...devices['Desktop Chrome'],
    baseURL: process.env.BASE_URL || 'http://127.0.0.1:8002',
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    actionTimeout: 30000,
    navigationTimeout: 30000,
    reducedMotion: 'reduce',
    locale: 'en-US',
    timezoneId: 'UTC',
  },
  expect: {
    timeout: 15000,
  },
  projects: [
    {
      name: 'chromium-ui-audit',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
})
