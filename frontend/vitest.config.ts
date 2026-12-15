import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'
import path from 'path'
import { fileURLToPath } from 'url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))

export default defineConfig({
  plugins: [react()],
  test: {
    globals: true,
    // vmThreads sets the jsdom environment up once per worker instead of
    // once per test file (forks), while each file still gets a fresh VM
    // context. Keep only if CI shard walls drop with no new failures.
    pool: 'vmThreads',
    environment: 'jsdom',
    testTimeout: 15000,
    maxWorkers: 4,
    setupFiles: './src/unit/setup.ts',
    include: ['src/unit/**/*.{test,spec}.{ts,tsx}', 'src/test/network-budget/**/*.test.{ts,tsx}'],
    exclude: [
      '**/node_modules/**',
      '**/dist/**',
      '**/e2e/**',
      '**/.git/**',
      'src/test/**/*.spec.ts',
      'devtools-tests/**/*.spec.ts',
    ],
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
  },
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
})
