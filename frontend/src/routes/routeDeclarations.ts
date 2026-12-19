/**
 * Collected frontend routes: the single declaration list every consumer
 * derives from.
 *
 * Each area fragment (`coreRoutes`, `authRoutes`, …) declares its routes
 * once — path, chunk loader, layout, SEO classification and nav placement.
 * `App.tsx`, `seo/routeSeo.ts`, `components/Navigation.tsx`, the
 * sitemap/robots builders and `scripts/check_static_vercel_routing.mjs`
 * all read this collection, so a new page is one entry in its area fragment
 * and never an edit to a second hand-synced list. (New areas add one file
 * plus one import below, mirroring the thin `query/queryKeys.ts` aggregator;
 * `import.meta.glob` collection is not used because Node build scripts
 * import this chain directly and cannot evaluate Vite transforms.)
 */
import { accountRoutes } from './accountRoutes.ts'
import { authRoutes } from './authRoutes.ts'
import { coreRoutes } from './coreRoutes.ts'
import { discoverRoutes } from './discoverRoutes.ts'
import { readingRoutes } from './readingRoutes.ts'
import { redirectRoutes } from './redirectRoutes.ts'
import type {
  ComponentRouteDeclaration,
  NavGroupId,
  NavIconName,
  RouteDeclaration,
  RouteSeoEntry,
} from './routeDeclaration.ts'
import { seoEntryFor } from './routeDeclaration.ts'

export type {
  ComponentRouteDeclaration,
  NavGroupId,
  NavIconName,
  RedirectRouteDeclaration,
  RouteDeclaration,
  RouteIndexability,
  RouteLayout,
  RouteLoader,
  RouteModule,
  RouteNavDeclaration,
  RouteSeoDeclaration,
  RouteSeoEntry,
} from './routeDeclaration.ts'
export { APP_DESCRIPTION, APP_TITLE, UTILITY_DESCRIPTION } from './routeDeclaration.ts'

export const APP_ROUTES: readonly RouteDeclaration[] = [
  ...coreRoutes,
  ...authRoutes,
  ...redirectRoutes,
  ...readingRoutes,
  ...discoverRoutes,
  ...accountRoutes,
]

function assertUniquePaths(routes: readonly RouteDeclaration[]): void {
  const seen = new Set<string>()
  for (const route of routes) {
    if (seen.has(route.path)) {
      throw new Error(`Duplicate frontend route declaration for path ${route.path}`)
    }
    seen.add(route.path)
  }
}

assertUniquePaths(APP_ROUTES)

/** Component routes in declaration order (redirects excluded). */
export function componentRoutes(
  routes: readonly RouteDeclaration[] = APP_ROUTES,
): ComponentRouteDeclaration[] {
  return routes.filter(
    (route): route is ComponentRouteDeclaration => route.kind === 'component',
  )
}

/**
 * Chunk loaders keyed by declaration `key` (plus `guestKey` loaders), the
 * derived replacement for the hand-written `routeModules` map: one loader
 * per key, so the reading-list editor chunk is shared by both of its paths.
 */
export function routeLoaders(
  routes: readonly RouteDeclaration[] = APP_ROUTES,
): Readonly<Record<string, ComponentRouteDeclaration['loader']>> {
  const loaders = new Map<string, ComponentRouteDeclaration['loader']>()
  const register = (key: string, loader: ComponentRouteDeclaration['loader']) => {
    const existing = loaders.get(key)
    if (existing && existing !== loader) {
      throw new Error(`Conflicting loaders declared for route chunk key ${key}`)
    }
    loaders.set(key, loader)
  }
  for (const route of componentRoutes(routes)) {
    register(route.key, route.loader)
    if (route.guestKey && route.guestLoader) register(route.guestKey, route.guestLoader)
  }
  return Object.fromEntries(loaders)
}

/**
 * Derived SEO table. The `*` catch-all declaration is excluded: it becomes
 * the private fallback entry instead (see {@link fallbackSeoEntry}).
 */
export function deriveRouteSeoTable(
  routes: readonly RouteDeclaration[] = APP_ROUTES,
): RouteSeoEntry[] {
  return routes.flatMap(route => (route.path === '*' ? [] : [seoEntryFor(route)]))
}

/** SEO entry for unknown paths: always private so new routes never index. */
export function fallbackSeoEntry(
  routes: readonly RouteDeclaration[] = APP_ROUTES,
): RouteSeoEntry {
  const catchAll = routes.find(route => route.path === '*')
  return catchAll
    ? seoEntryFor(catchAll)
    : {
        pattern: '*',
        visibility: 'private',
        canonicalPath: null,
        title: 'Comic Pile',
        description:
          'ComicPile personal comic reading queue. Sign in to roll for your next read.',
      }
}

export interface DerivedNavItem {
  path: string
  label: string
  mobileLabel?: string
  icon: NavIconName
  ariaLabel: string
  alsoActiveFor?: readonly string[]
}

/** Nav items declared for one group, in `order` sequence. */
export function navItemsForGroup(
  group: NavGroupId,
  routes: readonly RouteDeclaration[] = APP_ROUTES,
): DerivedNavItem[] {
  return componentRoutes(routes)
    .filter(route => route.nav?.group === group)
    .sort((a, b) => (a.nav?.order ?? 0) - (b.nav?.order ?? 0))
    .map(route => ({
      path: route.path,
      label: route.nav!.label,
      mobileLabel: route.nav!.mobileLabel,
      icon: route.nav!.icon,
      ariaLabel: route.nav!.ariaLabel,
      alsoActiveFor: route.nav!.alsoActiveFor,
    }))
}

/**
 * Retired path prefixes that keep a static prerender-shell entry in
 * `vercel.json`, preserving the pre-derivation serving behaviour for paths
 * that no longer have routes (their `$1.html` dest simply does not exist).
 */
export const LEGACY_SPA_PATHS: readonly string[] = [
  'continuity-plans',
  'continuity-plans/events',
  'continuity-plans/new',
  'crossovers',
  'identity-inbox',
]

/**
 * Every non-parameterized route has a prerendered `${path}.html` shell
 * (see `frontend/scripts/generate-route-html.mjs`); plus the legacy
 * prefixes above. Sorted, as committed in `vercel.json`.
 */
export function spaPrerenderPaths(
  routes: readonly RouteDeclaration[] = APP_ROUTES,
): string[] {
  const declared = routes.flatMap(route =>
    route.path !== '/' && route.path !== '*' && !route.path.includes(':')
      ? [route.path.slice(1)]
      : [],
  )
  return Array.from(new Set([...declared, ...LEGACY_SPA_PATHS])).sort()
}

/** The exact `src` pattern the committed SPA-shell route in vercel.json must carry. */
export function spaPrerenderSrc(routes: readonly RouteDeclaration[] = APP_ROUTES): string {
  return `/(${spaPrerenderPaths(routes).join('|')})(\\.html)?`
}
