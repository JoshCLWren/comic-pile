import type { RouteDeclaration } from './routeDeclaration.ts'
import { APP_DESCRIPTION, APP_TITLE } from './routeDeclaration.ts'

const LANDING_TITLE = 'ComicPile — A dice-driven reading stack for your comic collection'
const LANDING_DESCRIPTION =
  'ComicPile is a dice-driven reading stack for your comic collection. ' +
  'Build your stack, roll the die, and read what comes up — reading-order aware and self-hosted.'

export const coreRoutes: readonly RouteDeclaration[] = [
  {
    kind: 'component',
    path: '/',
    key: 'roll',
    loader: () => import('../pages/RollPage'),
    guestKey: 'landing',
    guestLoader: () => import('../pages/LandingPage'),
    layout: 'root',
    seo: {
      visibility: 'public-indexable',
      canonicalPath: '/',
      title: LANDING_TITLE,
      description: LANDING_DESCRIPTION,
    },
    nav: { group: 'reading', label: 'Roll', icon: 'roll', ariaLabel: 'Roll page', order: 1 },
  },
  {
    kind: 'component',
    path: '*',
    key: 'notFound',
    loader: () => import('../pages/NotFoundPage'),
    layout: 'notFound',
    seo: { visibility: 'private', title: APP_TITLE, description: APP_DESCRIPTION },
  },
]
