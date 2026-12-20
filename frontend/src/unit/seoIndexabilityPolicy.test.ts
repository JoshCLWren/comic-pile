/**
 * Cross-artifact regression guard for the public indexability policy (issue #3064).
 *
 * Routes are declared once in `frontend/src/routes/*Routes.ts`; the SEO
 * table, the generated `robots.txt` and the sitemap all derive from those
 * declarations, so this guard proves the derivations still agree: every
 * declared route is classified exactly once, every non-indexable route is
 * covered by a generated `Disallow:` prefix, and the indexable surface
 * stays exactly the landing page. (Drift between the declarations and the
 * committed `vercel.json` SPA shell list is guarded separately by
 * `scripts/check_static_vercel_routing.mjs`.)
 */

import { describe, expect, test } from 'vitest'

import { APP_ROUTES } from '../routes/routeDeclarations'
import { robotsDisallowPrefixes } from '../routes/routeDeclaration'
import { ROUTE_SEO_TABLE, indexableRoutes, matchRouteSeo } from '../seo/routeSeo'

/** Turn a route pattern into a concrete path by filling `:param` segments. */
function concreteSamplePath(pattern: string): string {
  return pattern
    .split('/')
    .map(segment => (segment.startsWith(':') ? 'sample' : segment))
    .join('/')
}

describe('public indexability policy stays consistent across artifacts', () => {
  test('every declared route is classified in the SEO table', () => {
    const declaredPatterns = APP_ROUTES.map(route => route.path).filter(p => p !== '*')
    const tablePatterns = ROUTE_SEO_TABLE.map(entry => entry.pattern)

    expect(tablePatterns).toEqual(declaredPatterns)
  })

  test('every SEO table route corresponds to a declared route', () => {
    const declared = new Set(APP_ROUTES.map(route => route.path))
    const tableOnly = ROUTE_SEO_TABLE.map(entry => entry.pattern).filter(
      pattern => !declared.has(pattern),
    )
    expect(tableOnly, `SEO table routes absent from declarations: ${tableOnly.join(', ')}`).toEqual([])
  })

  test('generated robots prefixes disallow every non-indexable route and allow the landing page', () => {
    const prefixes = robotsDisallowPrefixes(ROUTE_SEO_TABLE)
    const notDisallowed: string[] = []

    for (const entry of ROUTE_SEO_TABLE) {
      if (entry.visibility === 'public-indexable') {
        continue
      }
      const samplePath = concreteSamplePath(entry.pattern)
      if (!prefixes.some(prefix => samplePath.startsWith(prefix))) {
        notDisallowed.push(entry.pattern)
      }
    }

    expect(
      notDisallowed,
      `non-indexable routes missing a generated robots Disallow: ${notDisallowed.join(', ')}`,
    ).toEqual([])

    for (const entry of indexableRoutes()) {
      const samplePath = concreteSamplePath(entry.pattern)
      expect(prefixes.some(prefix => samplePath.startsWith(prefix))).toBe(false)
    }
  })

  test('the sitemap surface is exactly the indexable route set', () => {
    const indexable = indexableRoutes()
    expect(indexable.map(entry => entry.pattern)).toEqual(['/'])
    for (const entry of indexable) {
      expect(entry.canonicalPath).toBe('/')
    }
  })

  test('unknown paths still default to private and non-indexable', () => {
    const entry = matchRouteSeo('/not-a-declared-route')
    expect(entry.visibility).toBe('private')
    expect(entry.canonicalPath).toBeNull()
  })
})
