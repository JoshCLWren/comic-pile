import { readFileSync } from 'node:fs'
import path from 'node:path'
import { describe, expect, it } from 'vitest'

import { APP_ROUTES } from '../routes/routeDeclarations'

const frontendRoot = path.resolve(import.meta.dirname, '../..')

describe('What’s new wiring', () => {
  it('keeps the authenticated route and More-menu link wired to the page', () => {
    const route = APP_ROUTES.find(entry => entry.path === '/whats-new')

    expect(route?.kind).toBe('component')
    if (route?.kind !== 'component') return
    expect(route.layout).toBe('private')
    expect(route.key).toBe('whatsNew')
    expect(route.nav?.group).toBe('account')
    expect(route.nav?.label).toBe("What's New")
  })

  it('reads the database-backed release API through the canonical releases query', () => {
    const pageSource = readFileSync(
      path.join(frontendRoot, 'src/pages/WhatsNewPage.tsx'),
      'utf-8',
    )
    const hookSource = readFileSync(
      path.join(frontendRoot, 'src/hooks/useReleases.ts'),
      'utf-8',
    )
    const queryKeysSource = readFileSync(
      path.join(frontendRoot, 'src/query/queryKeys.ts'),
      'utf-8',
    )
    const releaseApiSource = readFileSync(
      path.join(frontendRoot, 'src/services/api-releases.ts'),
      'utf-8',
    )
    const viteConfigSource = readFileSync(path.join(frontendRoot, 'vite.config.ts'), 'utf-8')

    expect(pageSource).toContain('useReleases')
    expect(pageSource).not.toContain('releasesApi.list')
    expect(hookSource).toContain('../services/api-releases')
    expect(hookSource).toContain('queryKeys.releases.list')
    expect(queryKeysSource).toContain('releases:')
    expect(releaseApiSource).toContain("'/api/v2/releases'")
    expect(pageSource).not.toContain('/changelog.md')
    expect(viteConfigSource).not.toContain('changelogAsset')
    expect(viteConfigSource).not.toContain('docs/changelog')
  })
})
