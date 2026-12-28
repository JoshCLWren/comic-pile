import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: './src/test',
  testMatch: '**/record-7827.local.ts',
  fullyParallel: false,
  retries: 0,
  workers: 1,
  timeout: 120000,
  reporter: [['list']],
  outputDir: '/tmp/opencode/pw-7827-record-results',
  use: {
    ...devices['Desktop Chrome'],
    baseURL: 'http://127.0.0.1:8002',
    trace: 'off',
    screenshot: 'off',
    video: 'on',
    actionTimeout: 30000,
    navigationTimeout: 30000,
    reducedMotion: 'reduce',
    locale: 'en-US',
    timezoneId: 'UTC',
    launchOptions: { executablePath: '/usr/bin/chromium' },
  },
  expect: { timeout: 15000 },
  projects: [
    {
      name: 'chromium-ui-audit-phone',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 390, height: 844 },
        launchOptions: { executablePath: '/usr/bin/chromium' },
      },
    },
    {
      name: 'chromium-ui-audit-desktop',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1440, height: 900 },
        launchOptions: { executablePath: '/usr/bin/chromium' },
      },
    },
  ],
})
