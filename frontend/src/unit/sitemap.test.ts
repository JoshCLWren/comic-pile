import { describe, expect, test } from 'vitest'
import {
  ROUTE_SEO_TABLE,
  indexableRoutes,
  isIndexablePath,
} from '../seo/routeSeo'

describe('sitemap generation regression', () => {
  test('indexable routes match the canonical public surface', () => {
    const indexable = indexableRoutes()
    
    // Only the landing page should be indexable
    expect(indexable.map(entry => entry.pattern)).toEqual(['/'])
    
    // Each indexable route must have a canonical path
    for (const entry of indexable) {
      expect(entry.canonicalPath).toBe('/')
    }
  })

  test('no private or public-noindex routes are accidentally indexable', () => {
    const privatePaths = [
      '/queue',
      '/thread/42',
      '/creators',
      '/creators/x-men',
      '/history',
      '/sessions/abc',
      '/crossovers',
      '/crossovers/events',
      '/crossovers/age-of-apocalypse',
      // Retired Reading Plan URLs now redirect to /reading-lists. They stay
      // non-indexable through the private fallback rather than owning a
      // canonical SEO entry of their own.
      '/continuity-plans',
      '/continuity-plans/new',
      '/continuity-plans/events',
      '/continuity-plans/7',
      '/continuity-plans/7/edit',
      '/whats-new',
      '/glossary',
    ]

    for (const path of privatePaths) {
      expect(isIndexablePath(path)).toBe(false)
    }

    const publicNoindexPaths = [
      '/login',
      '/register',
      '/forgot-password',
      '/reset-password',
      '/demo',
      '/rate',
      '/analytics',
      '/help',
    ]

    for (const path of publicNoindexPaths) {
      expect(isIndexablePath(path)).toBe(false)
    }
  })

  test('indexable routes have stable canonical URLs', () => {
    const indexable = indexableRoutes()

    for (const entry of indexable) {
      // `indexableRoutes()` only returns public-indexable entries, and the
      // route table contract gives every one of them a canonical path.
      const canonicalPath = entry.canonicalPath
      if (canonicalPath === null) {
        throw new Error(`indexable route ${entry.pattern} has no canonicalPath`)
      }

      // Canonical path must be a non-empty string starting with /
      expect(canonicalPath).toMatch(/^\//)

      // No trailing slash except root
      if (canonicalPath !== '/') {
        expect(canonicalPath).not.toMatch(/\/$/)
      }
    }
  })

  test('route table and sitemap generation logic stay in sync', () => {
    // This test ensures that if someone adds a new route to routeSeo.ts
    // and marks it as public-indexable, they must also give it a canonical
    // path. `scripts/generate-sitemap.mjs` refuses to build a sitemap for an
    // indexable entry without one, and `scripts/generate-sitemap.test.mjs`
    // asserts the generated artifact lists exactly these canonical URLs.
    const indexable = indexableRoutes()

    for (const entry of indexable) {
      const canonicalPath = entry.canonicalPath
      if (canonicalPath === null) {
        throw new Error(`indexable route ${entry.pattern} has no canonicalPath`)
      }

      expect(canonicalPath.length).toBeGreaterThan(0)
      expect(canonicalPath.startsWith('/')).toBe(true)
    }
  })

  test('exactly one indexable route exists (the landing page)', () => {
    const indexable = indexableRoutes()
    expect(indexable.length).toBe(1)
    expect(indexable[0].pattern).toBe('/')
  })

  test('route table completeness - all known routes are classified', () => {
    // This test documents all known routes in the application.
    // If a new route is added to App.tsx, it must be added here too.
    // `seoIndexabilityPolicy.test.ts` derives the route list straight from
    // App.tsx so the two checks stay independent: this one names the expected
    // set, that one proves App.tsx and the table never disagree.
    const knownPatterns = new Set(ROUTE_SEO_TABLE.map(e => e.pattern))
    
    // These are all the route patterns from App.tsx. Crossover events moved
    // from /continuity-plans/events to /crossovers/events, and the retired
    // Reading Plan editor/detail URLs survive only as redirects.
    const appRoutes = [
      '/',
      '/login',
      '/register',
      '/forgot-password',
      '/reset-password',
      '/demo',
      '/rate',
      '/analytics',
      '/roll',
      '/help',
      '/queue',
      '/thread/:id',
      '/threads/:id',
      '/creators',
      '/creators/compare',
      '/creators/:creatorKey',
      '/history',
      '/sessions/:id',
      '/crossovers',
      '/crossovers/events',
      '/crossovers/:group',
      '/continuity-plans',
      '/continuity-plans/*',
      '/cbl-sources',
      '/whats-new',
      '/glossary',
    ]

    // The legacy Plan URLs are redirect-only routes. routeSeo.ts intentionally
    // no longer classifies them, so the private fallback keeps them
    // non-indexable and they cannot accidentally acquire a canonical URL.
    const retiredRedirectRoutes = ['/continuity-plans', '/continuity-plans/*']
    for (const route of retiredRedirectRoutes) {
      expect(knownPatterns.has(route)).toBe(false)
      expect(isIndexablePath(route)).toBe(false)
    }

    for (const route of appRoutes.filter(pattern => !retiredRedirectRoutes.includes(pattern))) {
      expect(knownPatterns.has(route)).toBe(true)
    }
  })
})