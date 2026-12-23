import { defineConfig, devices } from '@playwright/test';

const isCI = !!process.env.CI;

export default defineConfig({
  testDir: './src/test',
  testMatch: '**/*.spec.ts',
  // Specs that navigate to the devtools dice-playground page are excluded
  // here: this default config runs against plain `vite build` output, which
  // never emits the playground page. Run them through the inventory-driven
  // regression lane (`pnpm run test:e2e:regression`, see
  // docs/E2E_CHROMIUM_REGRESSION.md), which builds with BUILD_DICE_PLAYGROUND=1.
  testIgnore: [
    '**/*.test.{js,jsx,ts,tsx}',
    '**/issue-6044-comic-faced-solids.spec.ts',
    '**/issue-6046-rigid-registration.spec.ts',
    '**/issue-6104-die-art-layer.spec.ts',
    '**/issue-6792-special-face-symbols.spec.ts',
    '**/issue-7129-firefox-webgl-viewport.spec.ts',
    '**/issue-7364-throw-spatial.spec.ts',
    '**/issue-7414-throw-bounce.spec.ts',
  ],
  fullyParallel: true,
  forbidOnly: isCI,
  retries: isCI ? 2 : 0,
  workers: isCI ? 1 : 4,
  timeout: 60 * 1000,
  reporter: isCI ? [['github'], ['list']] : [['list']],
  use: {
    baseURL: process.env.BASE_URL || 'http://localhost:9000',
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    actionTimeout: 30000,
    navigationTimeout: 30000,
  },
  expect: {
    timeout: 10000,
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
});
