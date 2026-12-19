import { defineConfig } from '@playwright/test'

// Temporary local-run config for issue #7364 validation; not committed.
export default defineConfig({
  testDir: './src/test',
  testMatch: 'issue-7364-throw-spatial.spec.ts',
  fullyParallel: false,
  workers: 1,
  timeout: 180 * 1000,
  reporter: [['list']],
  use: {
    baseURL: process.env.BASE_URL || 'http://127.0.0.1:9376',
    trace: 'retain-on-failure',
  },
  expect: {
    timeout: 10000,
  },
})
