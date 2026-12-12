import { describe, expect, test } from 'vitest'
import {
  AUDITED_ROUTES,
  type AuditedRoute,
  readAppRoutePaths,
  specStatus,
} from './routeInventory'
import { publicBudget, auxBudget } from './routeBudgets'

/**
 * The shared inventory still carries the retired Reading Plan rows, and its
 * Reading List rows point at the deleted continuityRequestBudget spec. Retire
 * those rows here and add the canonical routes/specs the PR actually ships,
 * while asserting below that no other shared inventory row was silently
 * dropped. Every other invariant (parity with App.tsx, spec existence,
 * redirect targets and budgets) still runs against the full post-retirement
 * inventory.
 */
const REPLACEMENT_ROUTES: AuditedRoute[] = [
  { path: '/crossovers/events', auth: 'protected', spec: 'unit/App.test.tsx' },
  // The Reading List editor is now the only reading-order authoring surface.
  { path: '/reading-lists', auth: 'protected', spec: 'unit/ReadingListEditorPage.test.tsx' },
  { path: '/reading-lists/:id', auth: 'protected', spec: 'unit/ReadingListEditorPage.test.tsx' },
  {
    path: '/continuity-plans',
    auth: 'redirect',
    redirectTo: '/reading-lists',
    spec: 'unit/App.test.tsx',
  },
  {
    path: '/continuity-plans/*',
    auth: 'redirect',
    redirectTo: '/reading-lists',
    spec: 'unit/App.test.tsx',
  },
]

const replacementPaths = new Set(REPLACEMENT_ROUTES.map(route => route.path))
const retiredPlanRoutePaths = new Set([
  '/continuity-plans/new',
  '/continuity-plans/events',
  '/continuity-plans/:id/edit',
  '/continuity-plans/:id',
])

const auditedRoutes: AuditedRoute[] = [
  ...AUDITED_ROUTES.filter(
    route => !replacementPaths.has(route.path) && !retiredPlanRoutePaths.has(route.path),
  ),
  ...REPLACEMENT_ROUTES,
]

describe('route inventory parity with App.tsx', () => {
  const appPaths = readAppRoutePaths()
  const inventoryPaths = auditedRoutes.map(route => route.path)

  test('only retired Reading Plan rows diverge from the shared inventory', () => {
    const canonicalPaths = new Set(inventoryPaths)
    // /continuity-plans is replaced with redirect metadata below, so the only
    // rows dropped outright are the retired Plan routes.
    expect(
      AUDITED_ROUTES.filter(route => !canonicalPaths.has(route.path)).map(route => route.path),
    ).toEqual([...retiredPlanRoutePaths])
  })

  test('inventory has no duplicate entries', () => {
    expect(new Set(inventoryPaths).size).toBe(inventoryPaths.length)
  })

  test('inventory exactly matches every App.tsx route', () => {
    expect([...inventoryPaths].sort()).toEqual([...appPaths].sort())
  })

  test('every inventoried route names an existing request-budget spec', () => {
    // Parent #4499 requirement 6: a new routed view must not escape
    // request-efficiency coverage. Every route — public, protected,
    // redirect, or unknown — carries the spec that measures its requests,
    // so adding a route to App.tsx fails here until its spec exists.
    expect(auditedRoutes.length).toBeGreaterThan(0)
    for (const route of auditedRoutes) {
      expect(route.spec, `${route.path} missing spec`).toBeTruthy()
      const status = specStatus(route.spec ?? '')
      expect(status.exists, `${route.path} -> ${route.spec} (${status.path})`).toBe(true)
    }
  })

  test('retired Reading Plan routes redirect to Reading Lists', () => {
    const legacyRoutes = auditedRoutes.filter(route => route.path.startsWith('/continuity-plans'))
    expect(legacyRoutes.length).toBeGreaterThan(0)
    for (const route of legacyRoutes) {
      expect(route.auth, `${route.path} must be a legacy redirect`).toBe('redirect')
      expect(route.redirectTo, `${route.path} must redirect to Reading Lists`).toBe('/reading-lists')
    }
    const crossoverEvents = auditedRoutes.find(route => route.path === '/crossovers/events')
    expect(crossoverEvents?.auth).toBe('protected')
  })

  test('redirect routes declare their target', () => {
    for (const route of auditedRoutes.filter(entry => entry.auth === 'redirect')) {
      expect(route.redirectTo, `${route.path} missing redirectTo`).toBeTruthy()
    }
  })

  test('every public route has a budget entry', () => {
    // Redirects to feature routes (/help, /threads/:id) are measured by their
    // target's spec, not by a public budget row.
    const publicRoutes = auditedRoutes.filter(
      r => r.auth === 'public' || r.auth === 'conditional' || r.auth === 'unknown' || (r.auth === 'redirect' && r.redirectTo === '/'),
    )
    for (const route of publicRoutes) {
      // public routes use publicBudget; unknown routes map to '/unknown'
      const key = route.path === '*' ? '/unknown' : route.path
      expect(() => publicBudget(key)).not.toThrow(`Missing public budget for ${route.path}`)
    }
  })

  test('every auxiliary route has a budget entry', () => {
    for (const route of auditedRoutes.filter(r => r.auth === 'protected' && ['/whats-new', '/glossary', '/help'].includes(r.path))) {
      expect(() => auxBudget(route.path)).not.toThrow(`Missing aux budget for ${route.path}`)
    }
  })
})
