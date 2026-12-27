import type { RouteDeclaration, RouteLoader } from './routeDeclaration.ts'
import { APP_TITLE } from './routeDeclaration.ts'

const readingListEditor: RouteLoader = () => import('../pages/ReadingListEditorPage')

export const readingRoutes: readonly RouteDeclaration[] = [
  {
    kind: 'component',
    path: '/queue',
    key: 'queue',
    loader: () => import('../pages/QueuePage'),
    layout: 'private',
    seo: { visibility: 'private', title: `My Comics — ${APP_TITLE}` },
    nav: { group: 'reading', label: 'My Comics', icon: 'queue', ariaLabel: 'My Comics page', order: 2 },
  },
  {
    kind: 'component',
    path: '/reading-lists',
    key: 'readingListEditor',
    loader: readingListEditor,
    layout: 'private',
    seo: { visibility: 'private', title: `Reading lists — ${APP_TITLE}` },
    nav: {
      group: 'reading',
      label: 'Reading Lists',
      mobileLabel: 'Lists',
      icon: 'lists',
      ariaLabel: 'Reading Lists page',
      order: 3,
      // The retained /cbl-sources deep link is part of Reading Lists (Discover).
      alsoActiveFor: ['/cbl-sources'],
    },
  },
  {
    kind: 'component',
    path: '/reading-lists/:id',
    key: 'readingListEditor',
    loader: readingListEditor,
    layout: 'private',
    seo: { visibility: 'private', title: `Reading list — ${APP_TITLE}` },
  },
  {
    kind: 'component',
    path: '/thread/:id',
    key: 'threadDetail',
    loader: () => import('../pages/ThreadDetailView'),
    layout: 'private',
    seo: { visibility: 'private', title: `Thread — ${APP_TITLE}` },
  },
  {
    kind: 'component',
    path: '/history',
    key: 'history',
    loader: () => import('../pages/HistoryPage'),
    layout: 'private',
    seo: { visibility: 'private', title: `History — ${APP_TITLE}` },
    nav: { group: 'reading', label: 'History', icon: 'history', ariaLabel: 'History page', order: 4 },
  },
  {
    kind: 'component',
    path: '/reader-stats',
    key: 'readerStats',
    loader: () => import('../pages/ReaderStatsPage'),
    layout: 'private',
    seo: {
      visibility: 'private',
      title: `Reading Stats — ${APP_TITLE}`,
      description:
        'Private reading streaks, calendar, totals and top series from your own completed reads.',
    },
  },
]
