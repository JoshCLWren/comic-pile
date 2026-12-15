import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'
import path from 'path'
import { fileURLToPath } from 'url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))

const include = ['src/unit/**/*.{test,spec}.{ts,tsx}', 'src/test/network-budget/**/*.test.{ts,tsx}']
const sharedExclude = [
  '**/node_modules/**',
  '**/dist/**',
  '**/e2e/**',
  '**/.git/**',
  'src/test/**/*.spec.ts',
  'devtools-tests/**/*.spec.ts',
]

// Suites that must keep the forks pool (one fresh process + jsdom realm per
// file). Under vmThreads the jsdom environment is set up once per worker and
// each file gets a fresh VM context inside that shared host realm, which
// changes three semantics these suites rely on — all observed as real
// failures in CI run 49597188193, with the same files green on forks:
// 1. Runtime TZ / fake-timer changes made inside the VM do not move the
//    worker-start timezone or the host-realm Date that jsdom's cookie jar
//    reads (readingContextDates, rollApi.queueSnooze).
// 2. jsdom globals copied into the VM context (window, document, location)
//    are non-configurable there, so tests that stub/delete them throw
//    "Cannot redefine property" (api-creators, responsive, runtimeChecks,
//    useDiagnostics — whose jsdom performance also lacks getEntriesByType
//    in the VM realm).
// 3. The host window and its listeners are shared by every file on a
//    worker, so listeners/module state from earlier files fire during
//    later files and skew exact request ledgers/counts
//    (rollQueueFanout4276.network, CustomCBLBuilder).
// api-proxy is forks-only for a fourth reason: it boots a real Vite dev
// server in-process, and Vite's native config validation rejects the
// VM-realm options object (BindingViteResolvePluginConfig type error).
// Every other suite runs in vmThreads, which sets the jsdom environment
// up once per worker instead of once per file (forks) while each file
// still gets a fresh VM context. Keep vmThreads only while CI shard
// walls drop with no new failures; move a suite here when it proves it
// needs the forks semantics above.
const forksOnlyFiles = [
  'src/unit/api-creators.test.ts',
  'src/unit/api-proxy.test.ts',
  'src/unit/CustomCBLBuilder.replacement.test.tsx',
  'src/unit/CustomCBLBuilder.test.tsx',
  'src/unit/readingContextDates.test.tsx',
  'src/unit/responsive.test.tsx',
  'src/unit/rollApi.queueSnooze.test.ts',
  'src/unit/runtimeChecks.test.ts',
  'src/unit/useDiagnostics.test.ts',
  'src/test/network-budget/rollQueueFanout4276.network.test.tsx',
]

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  test: {
    globals: true,
    environment: 'jsdom',
    testTimeout: 15000,
    setupFiles: './src/unit/setup.ts',
    coverage: {
      provider: 'v8',
      reporter: ['text', 'html', 'json'],
      include: ['src/**/*.{ts,tsx}'],
      exclude: [
        'node_modules/',
        'src/test/**',
        'src/unit/',
        'src/devtools/',
        'src/main.tsx',
        'src/fallback-main.tsx',
        'src/dice-playground-main.tsx',
        'src/ambient-canvas-main.tsx',
        '**/*.d.ts',
      ],
    },
    projects: [
      {
        extends: true,
        test: {
          name: 'vmthreads',
          pool: 'vmThreads',
          maxWorkers: 4,
          include,
          exclude: [...sharedExclude, ...forksOnlyFiles],
        },
      },
      {
        extends: true,
        test: {
          name: 'forks-isolated',
          pool: 'forks',
          maxWorkers: 4,
          include: forksOnlyFiles,
          exclude: sharedExclude,
        },
      },
    ],
  },
})
