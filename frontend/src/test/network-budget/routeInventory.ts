import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'

/** How a route gates access. */
export type RouteAuth = 'public' | 'protected' | 'conditional' | 'redirect' | 'unknown'

/** Existence check result for an audited route spec. */
export interface SpecStatus {
  path: string
  exists: boolean
}

/** One audited route declared in `frontend/src/routes/*Routes.ts`. */
export interface AuditedRoute {
  /** Exact route pattern from the route declaration. */
  path: string
  auth: RouteAuth
  /** Target for redirect-only routes. */
  redirectTo?: string
  /** Spec that measures this route's requests, relative to `frontend/src/`. */
  spec?: string
}

/**
 * Canonical audited route inventory.
 *
 * Every route declared in `frontend/src/routes/*Routes.ts` must appear
 * exactly once, and every entry must name the spec that measures its
 * requests. A newly added route therefore cannot enter the app without
 * request-efficiency coverage: the parity test fails until both the
 * inventory row and its spec exist (parent #4499 requirement 6).
 */
export const AUDITED_ROUTES: AuditedRoute[] = [
  { path: '/login', auth: 'public', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/register', auth: 'public', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/forgot-password', auth: 'public', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/reset-password', auth: 'public', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/demo', auth: 'public', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/rate', auth: 'redirect', redirectTo: '/', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/analytics', auth: 'redirect', redirectTo: '/', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/roll', auth: 'redirect', redirectTo: '/', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/', auth: 'conditional', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
  { path: '/queue', auth: 'protected', spec: 'unit/coreRouteRequestBudget.test.tsx' },
  { path: '/thread/:id', auth: 'protected', spec: 'unit/ThreadDetailView.request-budget.test.tsx' },
  { path: '/threads/:id', auth: 'redirect', redirectTo: '/thread/:id', spec: 'unit/App.test.tsx' },
  { path: '/creators/compare', auth: 'protected', spec: 'unit/creatorDiscoveryRequestBudget.test.tsx' },
  { path: '/creators/:creatorKey', auth: 'protected', spec: 'unit/creatorDiscoveryRequestBudget.test.tsx' },
  { path: '/history', auth: 'protected', spec: 'unit/coreRouteRequestBudget.test.tsx' },
  { path: '/reader-stats', auth: 'protected', spec: 'test/issue-5694-reader-stats.spec.ts' },
  { path: '/creators', auth: 'protected', spec: 'unit/creatorDiscoveryRequestBudget.test.tsx' },
  { path: '/reading-lists', auth: 'protected', spec: 'unit/continuityRequestBudget.test.tsx' },
  { path: '/reading-lists/:id', auth: 'protected', spec: 'unit/continuityRequestBudget.test.tsx' },
  { path: '/cbl-sources', auth: 'protected', spec: 'unit/creatorDiscoveryRequestBudget.test.tsx' },
  { path: '/whats-new', auth: 'protected', spec: 'test/network-budget/auxiliaryRoutes.network.test.tsx' },
  { path: '/glossary', auth: 'protected', spec: 'test/network-budget/auxiliaryRoutes.network.test.tsx' },
  { path: '/search', auth: 'protected', spec: 'unit/SearchPage.test.tsx' },
  { path: '/settings', auth: 'protected', spec: 'unit/SettingsPage.test.tsx' },
  { path: '/more', auth: 'protected', spec: 'unit/MorePage.test.tsx' },
  { path: '/help', auth: 'redirect', redirectTo: '/glossary', spec: 'test/network-budget/auxiliaryRoutes.network.test.tsx' },
  { path: '*', auth: 'unknown', spec: 'test/network-budget/publicRoutes.network.test.tsx' },
]

/**
 * Extract every literal `path: '...'` / `path: "..."` from a route declaration module.
 *
 * @param source - Contents of a `frontend/src/routes/*Routes.ts` fragment.
 * @returns Declared route paths in source order.
 */
export function extractRoutePaths(source: string): string[] {
  const paths: string[] = []
  const pattern = /\bpath:\s*['"]([^'"]+)['"]/g
  let match: RegExpExecArray | null
  while ((match = pattern.exec(source)) !== null) {
    paths.push(match[1])
  }
  return paths
}

function routeDeclarationSourcePaths(): string[] {
  const routesDir = resolve(process.cwd(), 'src/routes')
  return readdirSync(routesDir)
    .filter((name) => name.endsWith('Routes.ts'))
    .sort()
    .map((name) => resolve(routesDir, name))
}

/**
 * Read and parse the production route declarations (the single source of truth).
 *
 * @returns Every declared app route path.
 */
export function readAppRoutePaths(): string[] {
  return routeDeclarationSourcePaths().flatMap((filePath) =>
    extractRoutePaths(readFileSync(filePath, 'utf8')),
  )
}

/**
 * Resolve an audited spec path relative to `frontend/src/`.
 *
 * @param spec - Spec path from {@link AUDITED_ROUTES}.
 * @returns Absolute path and whether it exists.
 */
export function specStatus(spec: string): SpecStatus {
  const path = resolve(process.cwd(), 'src', spec)
  return { path, exists: existsSync(path) }
}
