import type { RouteDeclaration } from './routeDeclaration.ts'
import { APP_TITLE } from './routeDeclaration.ts'

export const accountRoutes: readonly RouteDeclaration[] = [
  {
    kind: 'component',
    path: '/settings',
    key: 'settings',
    loader: () => import('../pages/SettingsPage'),
    layout: 'private',
    seo: {
      visibility: 'private',
      title: `Settings — ${APP_TITLE}`,
      description: 'Manage your account, preferences and sign-out.',
    },
    nav: {
      group: 'account',
      label: 'Settings',
      icon: 'settings',
      ariaLabel: 'Settings page',
      order: 1,
    },
  },
  {
    kind: 'component',
    path: '/more',
    key: 'more',
    loader: () => import('../pages/MorePage'),
    layout: 'private',
    seo: {
      visibility: 'private',
      title: `More — ${APP_TITLE}`,
      description: 'Access discovery, management, settings and help destinations.',
    },
  },
]
