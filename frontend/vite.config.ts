import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import sri from 'vite-plugin-sri'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawnSync } from 'node:child_process'
import { createApiProxy } from './scripts/api-proxy.ts'

const __dirname = path.dirname(fileURLToPath(import.meta.url))

// Devtools fixtures are test harnesses, never shipped to production; the
// inventory regression lane builds with BUILD_DICE_PLAYGROUND=1 and/or
// BUILD_AMBIENT_CANVAS=1 so its ingress can serve the pages the fixture
// specs navigate to.
const devtoolsInputs: Record<string, string> = {}
if (process.env.BUILD_DICE_PLAYGROUND === '1') {
  devtoolsInputs['dice-playground'] = path.resolve(__dirname, 'dice-playground.html')
}
if (process.env.BUILD_AMBIENT_CANVAS === '1') {
  devtoolsInputs['ambient-canvas'] = path.resolve(__dirname, 'ambient-canvas.html')
}
const rollupInput =
  Object.keys(devtoolsInputs).length > 0
    ? { main: path.resolve(__dirname, 'index.html'), ...devtoolsInputs }
    : undefined

function sitemapPlugin() {
  return {
    name: 'sitemap-generator',
    // Vite 8 can invoke closeBundle before writing index.html. Route SEO
    // generation consumes the built HTML, so wait for the writeBundle hook.
    writeBundle() {
      // Generate sitemap
      const sitemapScriptPath = path.resolve(__dirname, 'scripts', 'generate-sitemap.mjs')
      const sitemapResult = spawnSync('node', [sitemapScriptPath], {
        stdio: 'inherit',
        env: { ...process.env, NODE_ENV: 'production' },
      })
      if (sitemapResult.status !== 0) {
        throw new Error('Sitemap generation failed')
      }

      // Generate route-specific HTML files
      const htmlScriptPath = path.resolve(__dirname, 'scripts', 'generate-route-html.mjs')
      const htmlResult = spawnSync('node', [htmlScriptPath], {
        stdio: 'inherit',
        env: { ...process.env, NODE_ENV: 'production' },
      })
      if (htmlResult.status !== 0) {
        throw new Error('Route HTML generation failed')
      }
    },
  }
}

export default defineConfig(() => ({
  base: '/',
  plugins: [react(), sri({ algorithm: 'sha384' }), sitemapPlugin()],
  server: {
    host: '0.0.0.0',
    proxy: {
      '/api': createApiProxy(process.env.VITE_NATIVE_API_URL || 'http://localhost:8010'),
    },
  },
  build: {
    outDir: '../static/react',
    emptyOutDir: true,
    rollupOptions: {
      input: rollupInput,
      output: {
        manualChunks(id) {
          if (id.includes('three')) return 'three'
          if (id.includes('node_modules')) return 'vendor'
          return undefined
        },
      },
    },
    chunkSizeWarningLimit: 550,
  },
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
}))
