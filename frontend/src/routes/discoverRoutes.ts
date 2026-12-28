import type { RouteDeclaration } from './routeDeclaration.ts'
import { APP_TITLE } from './routeDeclaration.ts'

export const discoverRoutes: readonly RouteDeclaration[] = [
  {
    kind: 'component',
    path: '/creators/compare',
    key: 'creatorComparison',
    loader: () => import('../pages/CreatorComparisonPage'),
    layout: 'private',
    seo: { visibility: 'private', title: `Compare creators — ${APP_TITLE}` },
  },
  {
    kind: 'component',
    path: '/creators',
    key: 'creators',
    loader: () => import('../pages/CreatorsPage'),
    layout: 'private',
    seo: { visibility: 'private', title: `Creators — ${APP_TITLE}` },
    nav: {
      group: 'explore',
      label: 'Creators',
      icon: 'creators',
      ariaLabel: 'Creators page',
      order: 1,
    },
  },
  {
    kind: 'component',
    path: '/creators/:creatorKey',
    key: 'creatorDetail',
    loader: () => import('../pages/CreatorDetailPage'),
    layout: 'private',
    seo: { visibility: 'private', title: `Creator — ${APP_TITLE}` },
  },
  {
    kind: 'component',
    path: '/search',
    key: 'search',
    loader: () => import('../pages/SearchPage'),
    layout: 'private',
    seo: {
      visibility: 'private',
      title: `Search — ${APP_TITLE}`,
      description: 'Search your owned comics, series, Reading Lists and creators.',
    },
    nav: { group: 'explore', label: 'Search', icon: 'search', ariaLabel: 'Search page', order: 2 },
  },
  {
    kind: 'component',
    path: '/cbl-sources',
    key: 'cblBrowser',
    loader: () => import('../pages/CblBrowserPage'),
    layout: 'private',
    seo: {
      visibility: 'private',
      title: `Shared Reading Lists — ${APP_TITLE}`,
      description:
        'Browse trusted reading-order sources and add them to Reading Lists you own in ComicPile.',
    },
  },
  {
    kind: 'component',
    path: '/whats-new',
    key: 'whatsNew',
    loader: () => import('../pages/WhatsNewPage'),
    layout: 'private',
    seo: { visibility: 'private', title: `What's new — ${APP_TITLE}` },
    nav: {
      group: 'account',
      label: "What's New",
      icon: 'new',
      ariaLabel: "What's new page",
      order: 2,
    },
  },
  {
    kind: 'component',
    path: '/glossary',
    key: 'glossary',
    loader: () => import('../pages/HelpPage'),
    layout: 'private',
    seo: { visibility: 'private', title: `Glossary — ${APP_TITLE}` },
    nav: {
      group: 'account',
      label: 'Glossary & help',
      icon: 'glossary',
      ariaLabel: 'Glossary page',
      order: 3,
    },
  },
]
