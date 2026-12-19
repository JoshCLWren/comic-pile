import type { RouteDeclaration } from './routeDeclaration.ts'
import { APP_TITLE, UTILITY_DESCRIPTION } from './routeDeclaration.ts'

export const authRoutes: readonly RouteDeclaration[] = [
  {
    kind: 'component',
    path: '/login',
    key: 'login',
    loader: () => import('../pages/LoginPage'),
    layout: 'public',
    seo: {
      visibility: 'public-noindex',
      title: `Sign in — ${APP_TITLE}`,
      description: UTILITY_DESCRIPTION,
    },
  },
  {
    kind: 'component',
    path: '/register',
    key: 'register',
    loader: () => import('../pages/RegisterPage'),
    layout: 'public',
    seo: {
      visibility: 'public-noindex',
      title: `Create your queue — ${APP_TITLE}`,
      description: UTILITY_DESCRIPTION,
    },
  },
  {
    kind: 'component',
    path: '/forgot-password',
    key: 'forgotPassword',
    loader: () => import('../pages/ForgotPasswordPage'),
    layout: 'public',
    seo: {
      visibility: 'public-noindex',
      title: `Forgot password — ${APP_TITLE}`,
      description: UTILITY_DESCRIPTION,
    },
  },
  {
    kind: 'component',
    path: '/reset-password',
    key: 'resetPassword',
    loader: () => import('../pages/ResetPasswordPage'),
    layout: 'public',
    seo: {
      visibility: 'public-noindex',
      title: `Reset password — ${APP_TITLE}`,
      description: UTILITY_DESCRIPTION,
    },
  },
  {
    kind: 'component',
    path: '/demo',
    key: 'demoRoll',
    loader: () => import('../pages/DemoRollPage'),
    layout: 'demo',
    seo: {
      visibility: 'public-noindex',
      title: `Try the demo — ${APP_TITLE}`,
      description: UTILITY_DESCRIPTION,
    },
    nav: {
      group: 'account',
      label: 'Public demo',
      icon: 'demo',
      ariaLabel: 'Public demo page',
      order: 4,
    },
  },
]
