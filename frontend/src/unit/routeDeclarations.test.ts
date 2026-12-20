import { describe, expect, test } from 'vitest'

import {
  APP_ROUTES,
  componentRoutes,
  navItemsForGroup,
  routeLoaders,
  spaPrerenderPaths,
  spaPrerenderSrc,
} from '../routes/routeDeclarations'

describe('collected route declarations', () => {
  test('every declared path is unique', () => {
    const paths = APP_ROUTES.map(route => route.path)
    expect(new Set(paths).size).toBe(paths.length)
  })

  test('loaders cover every component key plus the root guest landing chunk', () => {
    const loaders = routeLoaders()
    for (const route of componentRoutes()) {
      expect(loaders[route.key], `loader for ${route.path}`).toBeTypeOf('function')
      if (route.guestKey) {
        expect(loaders[route.guestKey]).toBeTypeOf('function')
      }
    }
    // Keys the route prefetch layer warms by name must keep resolving.
    for (const key of ['roll', 'queue', 'threadDetail', 'landing']) {
      expect(loaders[key], key).toBeTypeOf('function')
    }
  })

  test('nav groups keep their established order', () => {
    expect(navItemsForGroup('reading').map(item => item.path)).toEqual([
      '/',
      '/queue',
      '/reading-lists',
      '/history',
    ])
    expect(navItemsForGroup('explore').map(item => item.path)).toEqual(['/creators', '/search'])
    expect(navItemsForGroup('account').map(item => item.path)).toEqual([
      '/settings',
      '/whats-new',
      '/glossary',
      '/demo',
    ])
  })

  test('the reading-lists item owns the cbl-sources active alias', () => {
    const item = navItemsForGroup('reading').find(entry => entry.path === '/reading-lists')
    expect(item?.alsoActiveFor).toEqual(['/cbl-sources'])
  })

  test('SPA prerender paths are every non-parameterized route plus legacy prefixes, sorted', () => {
    const paths = spaPrerenderPaths()
    expect(paths).toEqual([...paths].sort())
    for (const route of APP_ROUTES) {
      if (route.path === '/' || route.path === '*' || route.path.includes(':')) continue
      expect(paths).toContain(route.path.slice(1))
    }
    expect(paths).toContain('continuity-plans')
    const src = spaPrerenderSrc()
    expect(src.startsWith('/(')).toBe(true)
    expect(src.endsWith(')(\\.html)?')).toBe(true)
    expect(src).toContain('|login|')
  })
})
