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

/** Session marker: a stale chunk already reloaded this tab once. */
const ROUTE_CHUNK_RELOAD_KEY = 'comic-pile:route-chunk-reload'

type ReloadStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>

/** Dependencies of {@link loadRouteModule}; tests inject a fake reload/storage. */
export interface RouteModuleLoadDeps {
  modules: Readonly<Record<string, RouteLoader>>
  reload: () => void
  storage: ReloadStorage | null
}

function defaultStorage(): ReloadStorage | null {
  try {
    return window.sessionStorage
  } catch {
    // Storage can be unavailable (privacy modes); then a reload cannot be
    // remembered and is not attempted, so a broken chunk cannot loop.
    return null
  }
}

function takeReloadAllowance(storage: ReloadStorage | null): boolean {
  if (!storage) return false
  try {
    if (storage.getItem(ROUTE_CHUNK_RELOAD_KEY) === '1') return false
    storage.setItem(ROUTE_CHUNK_RELOAD_KEY, '1')
    return true
  } catch {
    return false
  }
}

/**
 * Load one route chunk, recovering once from a stale deployment.
 *
 * A tab that stayed open across a deploy still references the previous
 * build's hashed chunks. When the first navigation to a route then rejects its
 * dynamic import, `AppErrorBoundary` would replace the whole app with the
 * "ComicPile needs to reconnect" screen until the reader reloads by hand
 * (#7631). Reloading once into the current deployment is the recovery; the
 * session marker stops a genuinely broken chunk from reloading forever, in
 * which case the original error reaches the boundary.
 *
 * @param key - Declared route module key.
 * @param deps - Module table, reload callback and reload memory.
 * @returns The route module, or a promise that stays pending while the reload
 *   takes over the page.
 */
export async function loadRouteModule(
  key: RouteModuleKey,
  deps: RouteModuleLoadDeps = {
    modules: routeModules,
    reload: () => window.location.reload(),
    storage: defaultStorage(),
  },
): Promise<RouteModule> {
  const loader = deps.modules[key]
  if (!loader) throw new Error(`No route module declared for key "${key}"`)
  try {
    const module = await loader()
    // A successful navigation proves the current deployment is reachable;
    // a later deploy in this same tab may recover once more.
    try {
      deps.storage?.removeItem(ROUTE_CHUNK_RELOAD_KEY)
    } catch {
      // Storage write failures are not a navigation failure.
    }
    return module
  } catch (error) {
    if (!takeReloadAllowance(deps.storage)) throw error
    deps.reload()
    // The browser is replacing the document; keep Suspense pending instead of
    // painting the error boundary for a build that is already being discarded.
    return new Promise<RouteModule>(() => {
      // Settles only if the browser never completes the reload.
    })
  }
}

export function lazyRoute(key: RouteModuleKey): LazyExoticComponent<ComponentType> {
  return lazy(() => loadRouteModule(key))
}
