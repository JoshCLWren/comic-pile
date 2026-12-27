import { defineConfig, devices } from '@playwright/test'

const isCI = !!process.env.CI

const coldPhone = process.env.UI_AUDIT_COLD_PHONE_QUEUE === '1'
if (coldPhone && (
  process.env.GITHUB_ACTIONS !== 'true' ||
  process.env.GITHUB_EVENT_NAME !== 'workflow_dispatch' ||
  process.env.BASE_URL !== 'http://127.0.0.1:9000'
)) {
  throw new Error('Cold phone measurements require a manual dispatch against the disposable CI ingress.')
}

export default defineConfig({
  testDir: './src/test',
  testMatch: coldPhone ? '**/cold-queue.phone-profile.ts' : '**/*.audit.ts',
  fullyParallel: false,
  forbidOnly: isCI,
  // Temporary: one CI retry, until scripts/check_test_determinism.py covers
  // *.audit.ts. The GitHub reporter annotates every test that needed it, so a
  // flaky test stays visible. Cold phone runs are measurements: never repeat them.
  retries: isCI && !coldPhone ? 1 : 0,
  workers: 1,
  timeout: 6 * 60 * 1000,
  reporter: isCI ? [['list'], ['github']] : [['list']],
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
  projects: coldPhone
    ? [
        {
          name: 'cold-phone-queue',
          use: { ...devices['Pixel 7'], viewport: { width: 390, height: 844 } },
        },
      ]
    : [
        {
          name: 'chromium-ui-audit-phone',
          use: { ...devices['Desktop Chrome'], viewport: { width: 390, height: 844 } },
        },
        {
          name: 'chromium-ui-audit-desktop',
          use: { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } },
        },
      ],
})
