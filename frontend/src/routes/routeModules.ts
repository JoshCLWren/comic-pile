import { lazy } from 'react'
import type { ComponentType, LazyExoticComponent } from 'react'

/**
 * Retained route module loaders.
 *
 * Single source of truth for the code-split entry chunks. `App.tsx` builds every
 * `React.lazy()` route from these loaders, and the route prefetch layer
 * (`query/routePrefetch.ts`) invokes the same loader references so a prefetch
 * reuses the exact promise React will await on navigation (idempotent, no
 * duplicate chunk fetch).
 *
 * Collections were removed in #636; no collection route or module loader exists
 * here and none may be added. Retained routes only.
 */

export interface RouteModule {
  default: ComponentType
}

export type RouteModuleKey = keyof typeof routeModules

export const routeModules = {
  roll: () => import('../pages/RollPage'),
  queue: () => import('../pages/QueuePage'),
  threadDetail: () => import('../pages/ThreadDetailView'),
  creatorDetail: () => import('../pages/CreatorDetailPage'),
  creatorComparison: () => import('../pages/CreatorComparisonPage'),
  creatorShowcase: () => import('../pages/CreatorsShowcasePage'),
  creators: () => import('../pages/CreatorsPage'),
  history: () => import('../pages/HistoryPage'),
  readerStats: () => import('../pages/ReaderStatsPage'),
  session: () => import('../pages/SessionPage'),
  crossovers: () => import('../pages/CrossoversPage'),
  crossoverDetail: () => import('../pages/CrossoverDetailPage'),
  continuityPlanner: () => import('../pages/ContinuityPlannerPage'),
  continuityPlansIndex: () => import('../pages/ContinuityPlansIndexPage'),
  readingPlanDetail: () => import('../pages/ReadingPlanDetailPage'),
  readingListEditor: () => import('../pages/ReadingListEditorPage'),
  cblBrowser: () => import('../pages/CblBrowserPage'),
  glossary: () => import('../pages/HelpPage'),
  whatsNew: () => import('../pages/WhatsNewPage'),
  search: () => import('../pages/SearchPage'),
  settings: () => import('../pages/SettingsPage'),
  more: () => import('../pages/MorePage'),
  login: () => import('../pages/LoginPage'),
  register: () => import('../pages/RegisterPage'),
  forgotPassword: () => import('../pages/ForgotPasswordPage'),
  resetPassword: () => import('../pages/ResetPasswordPage'),
  duplicateReconciliation: () => import('../pages/DuplicateReconciliationPage'),
  landing: () => import('../pages/LandingPage'),
  demoRoll: () => import('../pages/DemoRollPage'),
  notFound: () => import('../pages/NotFoundPage'),
} as const satisfies Record<string, () => Promise<RouteModule>>

export function lazyRoute<K extends RouteModuleKey>(
  key: K,
): LazyExoticComponent<ComponentType> {
  // SAFETY: every routeModules entry is an identical import() shape resolving to a React component module.
  return lazy(routeModules[key] as () => Promise<{ default: ComponentType }>)
}
