/**
 * Shared shape of one frontend route declaration.
 *
 * Each route is declared exactly once, in a per-area fragment module beside
 * this file (see `routeDeclarations.ts` for the collected list). `App.tsx`
 * (rendering), `seo/routeSeo.ts` (indexability), `components/Navigation.tsx`
 * (nav placement), the sitemap/robots builders and the Vercel routing
 * checker all derive their views from these declarations, so adding a page
 * is one entry in one fragment — there is no second list to keep in sync.
 *
 * This module and the fragments it types are imported directly by Node
 * build/check scripts, so runtime imports in this directory carry `.ts`
 * extensions and no React runtime code may be imported here.
 */
import type { ComponentType } from 'react'

export type RouteIndexability = 'public-indexable' | 'public-noindex' | 'private'

/**
 * Which shell `App.tsx` wraps the page in:
 * - `root`: `/` only — guests see the landing page, signed-in users the app.
 * - `public`: `PublicRoute` + `PublicLayout` (auth utility pages).
 * - `demo`: signed-in users get the authenticated shell, guests the public one.
 * - `private`: `ProtectedRoute` + degraded-state wrapper + authenticated shell.
 * - `notFound`: the `*` catch-all in `NotFoundRoute` + `PublicLayout`.
 */
export type RouteLayout = 'root' | 'public' | 'demo' | 'private' | 'notFound'

export type NavGroupId = 'reading' | 'explore' | 'account'

/** Icon artwork lives in `Navigation.tsx`; declarations only name the icon. */
export type NavIconName =
  | 'roll'
  | 'queue'
  | 'history'
  | 'lists'
  | 'creators'
  | 'search'
  | 'settings'
  | 'more'
  | 'new'
  | 'glossary'
  | 'demo'

export const APP_TITLE = 'Comic Pile'
export const APP_DESCRIPTION =
  'ComicPile personal comic reading queue. Sign in to roll for your next read.'
export const UTILITY_DESCRIPTION =
  'ComicPile account utility page. This page is not indexed by search engines.'

export interface RouteSeoDeclaration {
  visibility: RouteIndexability
  /** Document title applied while this route is active. */
  title: string
  /** Defaults to {@link APP_DESCRIPTION} when omitted. */
  description?: string
  /**
   * Stable canonical path. Defaults to the route pattern for
   * `public-indexable` routes and `null` otherwise; only `/` is indexable.
   */
  canonicalPath?: string | null
}

export interface RouteNavDeclaration {
  group: NavGroupId
  label: string
  mobileLabel?: string
  icon: NavIconName
  ariaLabel: string
  /** Position within its group; groups render in declaration order. */
  order: number
  /** Extra concrete paths that should highlight this item as active. */
  alsoActiveFor?: readonly string[]
}

export type RouteModule = { default: ComponentType }
export type RouteLoader = () => Promise<RouteModule>

export interface ComponentRouteDeclaration {
  kind: 'component'
  /** Route pattern; `:param` segments match a single path segment. */
  path: string
  /** Chunk key shared with the route prefetch layer (`routeModules`). */
  key: string
  loader: RouteLoader
  /** Root layout only: chunk key/loader for the guest landing page. */
  guestKey?: string
  guestLoader?: RouteLoader
  layout: RouteLayout
  seo: RouteSeoDeclaration
  nav?: RouteNavDeclaration
}

export interface RedirectRouteDeclaration {
  kind: 'redirect'
  path: string
  /** Target path; `:param` segments are filled from the matched route. */
  redirectTo: string
  seo: RouteSeoDeclaration
}

export type RouteDeclaration = ComponentRouteDeclaration | RedirectRouteDeclaration

/** One row of the derived SEO table consumed by `seo/routeSeo.ts`. */
export interface RouteSeoEntry {
  /** Route pattern; `:param` segments match a single path segment. */
  pattern: string
  visibility: RouteIndexability
  /** Stable canonical path for indexable routes, `null` otherwise. */
  canonicalPath: string | null
  /** Document title applied while this route is active. */
  title: string
  /** Meta description applied while this route is active. */
  description: string
}

/**
 * Disallow prefixes with no route declaration: retired route families and
 * non-page surfaces that must stay out of the crawl index.
 */
export const EXTRA_ROBOTS_DISALLOWS: readonly string[] = [
  '/crossovers',
  '/continuity-plans',
  '/api/',
  '/debug/',
]

/**
 * Robots prefix for one route pattern: everything before the first
 * `:param` segment, slash-terminated (`/thread/:id` → `/thread/`), or the
 * pattern itself when it has no parameters.
 */
export function robotsDisallowPrefix(pattern: string): string {
  const segments = pattern.split('/')
  const paramIndex = segments.findIndex(segment => segment.startsWith(':'))
  if (paramIndex === -1) return pattern
  return `${segments.slice(0, paramIndex).join('/')}/`
}

/**
 * Every `Disallow:` prefix the generated robots.txt carries for a table:
 * one covering prefix per non-indexable entry (deduplicated, declaration
 * order), then the static extras.
 */
export function robotsDisallowPrefixes(
  entries: readonly RouteSeoEntry[],
): string[] {
  const prefixes: string[] = []
  const seen = new Set<string>()
  const add = (prefix: string) => {
    if (seen.has(prefix)) return
    seen.add(prefix)
    prefixes.push(prefix)
  }
  for (const entry of entries) {
    if (entry.visibility === 'public-indexable') continue
    add(robotsDisallowPrefix(entry.pattern))
  }
  for (const prefix of EXTRA_ROBOTS_DISALLOWS) add(prefix)
  return prefixes
}

/** Apply the shared SEO defaults to one declaration. */
export function seoEntryFor(declaration: RouteDeclaration): RouteSeoEntry {
  const { seo } = declaration
  return {
    pattern: declaration.path,
    visibility: seo.visibility,
    canonicalPath:
      seo.canonicalPath ?? (seo.visibility === 'public-indexable' ? declaration.path : null),
    title: seo.title,
    description: seo.description ?? APP_DESCRIPTION,
  }
}
