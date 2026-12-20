/**
 * Canonical route indexability table for ComicPile (issue #3065), derived
 * from the route declarations in `frontend/src/routes/` — classifying a
 * route happens once, on its declaration, and this module only projects
 * that classification into the table shape below.
 *
 * - `public-indexable`: crawlable public surface. Emits one stable canonical URL
 *   and stays crawlable without JavaScript via the prerendered `index.html`.
 * - `public-noindex`: public utility routes (auth, demo, redirects) that must
 *   not appear in search results.
 * - `private`: authenticated routes. Never crawl targets; the generated
 *   `robots.txt` disallows them and both the backend (`X-Robots-Tag`) and the
 *   {@link Seo} head manager emit `noindex, nofollow` for them.
 *
 * Unknown paths default to `private` so a newly added route can never
 * accidentally become indexable. The cross-artifact guard in
 * `frontend/src/unit/seoIndexabilityPolicy.test.ts` fails CI when the
 * derived table, the generated `robots.txt`, or the declarations disagree.
 */
import { APP_ROUTES, deriveRouteSeoTable, fallbackSeoEntry } from '../routes/routeDeclarations.ts'

export type { RouteIndexability, RouteSeoEntry } from '../routes/routeDeclaration.ts'
import type { RouteSeoEntry } from '../routes/routeDeclaration.ts'

export const ROUTE_SEO_TABLE: readonly RouteSeoEntry[] = deriveRouteSeoTable(APP_ROUTES)

const FALLBACK_ENTRY: RouteSeoEntry = fallbackSeoEntry(APP_ROUTES)

/** Normalize a pathname for table lookup: lowercase, no trailing slash. */
export function normalizeSeoPathname(pathname: string): string {
  const withoutQuery = pathname.split(/[?#]/, 1)[0] ?? ''
  const lower = withoutQuery.toLowerCase()
  if (lower.length > 1 && lower.endsWith('/')) {
    return lower.slice(0, -1)
  }
  return lower || '/'
}

function patternMatches(pattern: string, pathname: string): boolean {
  const patternSegments = pattern.split('/').filter(Boolean)
  const pathSegments = pathname.split('/').filter(Boolean)
  if (patternSegments.length !== pathSegments.length) {
    return false
  }
  return patternSegments.every(
    (segment, index) => segment.startsWith(':') || segment === pathSegments[index],
  )
}

/**
 * Look up the SEO entry for a pathname. Exact patterns win over `:param`
 * patterns regardless of declaration order (so `/creators/compare` never
 * resolves as `/creators/:creatorKey`). Unknown paths resolve to the
 * private fallback so new routes are never accidentally indexable.
 */
export function matchRouteSeo(pathname: string): RouteSeoEntry {
  const normalized = normalizeSeoPathname(pathname)
  const exact = ROUTE_SEO_TABLE.find(entry => entry.pattern === normalized)
  if (exact) return exact
  for (const entry of ROUTE_SEO_TABLE) {
    if (patternMatches(entry.pattern, normalized)) {
      return entry
    }
  }
  return FALLBACK_ENTRY
}

/** True only for the crawlable public surface (currently just `/`). */
export function isIndexablePath(pathname: string): boolean {
  return matchRouteSeo(pathname).visibility === 'public-indexable'
}

/** All indexable entries; each must expose exactly one stable canonical URL. */
export function indexableRoutes(): RouteSeoEntry[] {
  return ROUTE_SEO_TABLE.filter(entry => entry.visibility === 'public-indexable')
}
