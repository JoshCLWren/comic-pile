import { lazy } from 'react'
import type { ComponentType, LazyExoticComponent } from 'react'
import { routeLoaders } from './routeDeclarations.ts'
import type { RouteLoader, RouteModule } from './routeDeclaration.ts'

/**
 * Retained route module loaders, derived from the route declarations in
 * `routeDeclarations.ts` (one loader per declaration `key`, plus the root
 * route's guest landing loader).
 *
 * `App.tsx` builds every `React.lazy()` route from these loaders, and the
 * route prefetch layer (`query/routePrefetch.ts`) invokes the same loader
 * references so a prefetch reuses the exact promise React will await on
 * navigation (idempotent, no duplicate chunk fetch).
 *
 * Collections were removed in #636; no collection route or module loader exists
 * here and none may be added. Retained routes only.
 */

export type { RouteModule } from './routeDeclaration.ts'

export type RouteModuleKey = string

export const routeModules: Readonly<Record<string, RouteLoader>> = routeLoaders()

export function lazyRoute(key: RouteModuleKey): LazyExoticComponent<ComponentType> {
  const loader = routeModules[key]
  if (!loader) throw new Error(`No route module declared for key "${key}"`)
  // SAFETY: every routeModules entry is an identical import() shape resolving to a React component module.
  return lazy(loader as () => Promise<{ default: ComponentType }>)
}
