import type { RouteDeclaration } from './routeDeclaration.ts'
import { APP_TITLE, UTILITY_DESCRIPTION } from './routeDeclaration.ts'

/**
 * Compatibility redirects. Crawlers follow the redirect, so each source
 * stays `public-noindex` with no canonical of its own.
 */
export const redirectRoutes: readonly RouteDeclaration[] = [
  {
    kind: 'redirect',
    path: '/rate',
    redirectTo: '/',
    seo: { visibility: 'public-noindex', title: APP_TITLE },
  },
  {
    kind: 'redirect',
    path: '/analytics',
    redirectTo: '/',
    seo: { visibility: 'public-noindex', title: APP_TITLE },
  },
  {
    kind: 'redirect',
    path: '/roll',
    redirectTo: '/',
    seo: { visibility: 'public-noindex', title: `Roll the dice — ${APP_TITLE}` },
  },
  {
    kind: 'redirect',
    path: '/help',
    redirectTo: '/glossary',
    seo: {
      visibility: 'public-noindex',
      title: `Help — ${APP_TITLE}`,
      description: UTILITY_DESCRIPTION,
    },
  },
  {
    kind: 'redirect',
    path: '/threads/:id',
    redirectTo: '/thread/:id',
    seo: { visibility: 'public-noindex', title: APP_TITLE },
  },
]
