import { Suspense, useState, useEffect, useCallback, useRef } from 'react'
import type { ComponentType, ReactNode } from 'react'
import { BrowserRouter, Routes, Route, Navigate, useLocation, useParams } from 'react-router-dom'
import { QueryClientProvider, useQueryClient } from '@tanstack/react-query'
import { queryClient } from './query/queryClient'
import { initialAuthState, reconcileRestoredReader, useReaderCacheOwner } from './query/readerCachePersistence'
import { clearSessionCache, resumeQueriesAfterOutage } from './query/cacheEffects'
import { clearRollPendingSelectionsOnSignIn } from './state/rollPendingSelection'
import { clearCoverImageCache } from './utils/coverImageSource'
import {
  markAuthDegraded,
  markAuthRecovered,
  resetQueryRetryBudget,
} from './query/outageRetryBudget'
import { lazyRoute } from './routes/routeModules'
import { APP_ROUTES } from './routes/routeDeclarations'
import type { ComponentRouteDeclaration, RouteDeclaration } from './routes/routeDeclaration'
import Seo from './seo/Seo'
import { useRoutePrefetch } from './hooks/useRoutePrefetch'
import Navigation from './components/Navigation'
import LoadingSpinner from './components/LoadingSpinner'
import { RollLoading } from './pages/RollPage/components/RollPageFallbacks'
import type { BugReportReceipt, ReportType } from './components/BugReportModal'
import ResumeRecovery from './components/ResumeRecovery'
import {
  buildSessionRejectedError,
  clearAccessToken,
  getAccessToken,
  isSessionRefreshRejected,
  readStoredAccessToken,
  refreshSession,
  setAccessToken,
} from './services/api'
import { clearSessionHint, hasSessionHint, isAccessTokenExpired } from './services/authCookies'
import { authApi } from './services/api-auth'
import { isDefinitiveAuthenticationFailure, createAuthError, type AuthState, calculateRetryDelay } from './services/authState'
import type { AuthUser } from './types'
import { useBugReport } from './hooks/useBugReport'
import { useScrollRestoration } from './hooks/useScrollRestoration'
import { useReaderProgressCrossTabSync } from './hooks/useReaderProgressCrossTabSync'
import { useAuthDegradedState, ServiceUnavailableWrapper } from './hooks/useAuthDegradedState'
import type { DiagnosticData } from './hooks/useDiagnostics'
import { ToastProvider } from './contexts/ToastProvider'
import { BugReportRestoreProvider } from './contexts/BugReportRestoreContext'
import { NavCollapseProvider } from './contexts/NavCollapseContext'
import { AmbientWallProvider } from './contexts/AmbientWallContext'
import { AuthContext, AuthContextValue, AuthContextLegacyValue, useAuth } from './contexts/AuthContext'
import './index.css'

declare global {
  interface Window {
    __COMIC_PILE_ACCESS_TOKEN?: string
  }
}

const AUTH_BOOTSTRAP_TIMEOUT_MS = 15000
const AUTH_BOOTSTRAP_MAX_RETRIES = 5
const AUTH_RETRY_BASE_DELAY_MS = 1000

type BugReportSubmit = (
  reportType: ReportType,
  title: string,
  description: string,
  diagnosticData: DiagnosticData | null,
) => Promise<BugReportReceipt>

/** Credential-form paths whose guests skip the session bootstrap probe. */
const PUBLIC_AUTH_PATHS: ReadonlySet<string> = new Set(
  APP_ROUTES.flatMap(route =>
    route.kind === 'component' && route.layout === 'public' ? [route.path] : [],
  ),
)

// Route components are built once from the collected declarations
// (`routes/routeDeclarations.ts`); adding a page needs no new entry here.
const routeComponents = new Map<string, ReturnType<typeof lazyRoute>>()

function routedComponent(key: string) {
  let component = routeComponents.get(key)
  if (!component) {
    component = lazyRoute(key)
    routeComponents.set(key, component)
  }
  return component
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const client = useQueryClient()
  const sessionGeneration = useRef(0)
  const authChannelRef = useRef<BroadcastChannel | null>(null)
  const [authState, setAuthState] = useState<AuthState>(() => initialAuthState(PUBLIC_AUTH_PATHS.has(window.location.pathname)))
  useReaderCacheOwner(authState)
  const recoveryPromise = useRef<Promise<void> | null>(null)
  // Bootstrap retry bookkeeping is deliberately synchronous. React may defer a
  // state updater, so the attempt ordinal that schedules the next timer must
  // never be read back out of `authState` (#4269).
  const bootstrapRetryCountRef = useRef(0)
  const bootstrapTimerRef = useRef<number | null>(null)
  // A monotonically increasing epoch invalidates a timer callback that was
  // already queued when the retry was cancelled.
  const bootstrapScheduleEpochRef = useRef(0)
  // Automatic retry belongs to the bootstrap effect. Manual recovery, login,
  // logout, and unmount take ownership so a scheduled attempt cannot race them.
  const bootstrapAutoRetryRef = useRef(false)

  const cancelBootstrapRetry = useCallback(() => {
    if (bootstrapTimerRef.current !== null) {
      window.clearTimeout(bootstrapTimerRef.current)
      bootstrapTimerRef.current = null
    }
  }, [])

  const resetBootstrapRetry = useCallback(() => {
    bootstrapScheduleEpochRef.current += 1
    cancelBootstrapRetry()
    bootstrapRetryCountRef.current = 0
    bootstrapAutoRetryRef.current = false
  }, [cancelBootstrapRetry])

  const markDefinitivelyUnauthenticated = useCallback(() => {
    sessionGeneration.current += 1
    resetBootstrapRetry()
    resetQueryRetryBudget()
    recoveryPromise.current = null
    clearAccessToken()
    clearSessionHint()
    clearSessionCache(client)
    // Cover pixels belong to the ended session; never carry them into the
    // next account in this tab (#6723).
    clearCoverImageCache()
    setAuthState(prev => ({
      ...prev,
      status: 'unauthenticated',
      isLoading: false,
      user: null,
      error: null,
      retryCount: 0,
      lastRetryAt: null,
    }))
  }, [client, resetBootstrapRetry])

  const clearAuthError = useCallback(() => {
    setAuthState(prev => ({
      ...prev,
      error: null,
    }))
  }, [])

  const recoverSession = useCallback(
    (timeout?: number): Promise<void> => {
      if (recoveryPromise.current) return recoveryPromise.current
      const generation = sessionGeneration.current
      const attempt = (async () => {
        try {
          if (isSessionRefreshRejected()) {
            throw buildSessionRejectedError()
          }
          const accessToken = getAccessToken()
          // No credential and no session hint: this browser has never held a
          // session, so any probe could only fail (#7622).
          if (!accessToken && !hasSessionHint()) {
            throw buildSessionRejectedError()
          }
          // AuthProvider owns this recovery attempt. Suppress the interceptor's
          // automatic refresh so an exhausted retry cannot rotate the cookie twice.
          const validate = () => authApi.me({
            timeout,
            skipAuthRedirect: true,
            skipAuthRefresh: true,
          })
          let response: AuthUser
          if (!accessToken || isAccessTokenExpired(accessToken)) {
            // A cookie-only session or expired bearer token cannot authorize
            // /auth/me. Refresh first; a refresh 401 is terminal below.
            await refreshSession({ skipAuthRedirect: true })
            if (generation !== sessionGeneration.current) return
            response = await validate()
          } else {
            try {
              response = await validate()
            } catch (error) {
              if (generation !== sessionGeneration.current) return
              if (!isDefinitiveAuthenticationFailure(error) || isSessionRefreshRejected()) throw error
              await refreshSession({ skipAuthRedirect: true })
              if (generation !== sessionGeneration.current) return
              response = await validate()
            }
          }
          if (generation !== sessionGeneration.current) return
          // A successful recovery ends the outage for this bootstrap
          // generation: a retry scheduled by an older attempt must never fire
          // against the now-healthy session.
          resetBootstrapRetry()
          reconcileRestoredReader(client, response)
          setAuthState(prev => ({
            ...prev,
            status: 'authenticated',
            isLoading: false,
            user: response,
            error: null,
            retryCount: 0,
            lastRetryAt: null,
          }))
        } catch (error) {
          if (generation !== sessionGeneration.current) return
          if (isDefinitiveAuthenticationFailure(error)) {
            markDefinitivelyUnauthenticated()
          } else {
            const authError = createAuthError(error)
            // The bootstrap scheduler owns the automatic attempt ordinal; this
            // catch only publishes the degraded state and error.
            setAuthState(prev => ({
              ...prev,
              status: authError?.type === 'service_unavailable' ? 'service_unavailable' : 'network_error',
              isLoading: false,
              error: authError,
              lastRetryAt: Date.now(),
            }))
          }
          throw error
        }
      })().finally(() => {
        // A login/logout may have started a different generation's recovery.
        if (recoveryPromise.current === attempt) recoveryPromise.current = null
      })
      recoveryPromise.current = attempt
      return attempt
    }, [client, markDefinitivelyUnauthenticated, resetBootstrapRetry])

  const retryAuth = useCallback(() => {
    // Manual recovery takes over from the automatic budget before touching the
    // recovery promise, so a pending timer cannot issue a second /v2/auth/me.
    resetBootstrapRetry()
    setAuthState(prev => ({
      ...prev,
      isLoading: true,
      error: null,
      retryCount: 0,
      lastRetryAt: null,
    }))
    return recoverSession(AUTH_BOOTSTRAP_TIMEOUT_MS)
  }, [recoverSession, resetBootstrapRetry])
  const revalidateSession = recoverSession

  useEffect(() => {
    let isActive = true
    const bootstrapGeneration = sessionGeneration.current
    bootstrapScheduleEpochRef.current += 1
    cancelBootstrapRetry()
    bootstrapRetryCountRef.current = 0
    bootstrapAutoRetryRef.current = true
    const authChannel = typeof BroadcastChannel !== 'undefined' ? new BroadcastChannel('comic-pile-auth') : null
    authChannelRef.current = authChannel

    function scheduleRetry(error: unknown): void {
      if (!isActive || !bootstrapAutoRetryRef.current) return
      if (bootstrapGeneration !== sessionGeneration.current) return
      const currentRetryCount = bootstrapRetryCountRef.current
      if (currentRetryCount >= AUTH_BOOTSTRAP_MAX_RETRIES) return

      // The next-order attempt comes from the synchronous counter, never from
      // a React state updater that may not have run yet.
      const nextRetryCount = currentRetryCount + 1
      bootstrapRetryCountRef.current = nextRetryCount
      const authError = createAuthError(error)
      setAuthState(prev => ({
        ...prev,
        status: authError?.type === 'service_unavailable' ? 'service_unavailable' : 'network_error',
        isLoading: false,
        error: authError,
        retryCount: nextRetryCount,
        lastRetryAt: Date.now(),
      }))

      cancelBootstrapRetry()
      const scheduleEpoch = ++bootstrapScheduleEpochRef.current
      bootstrapTimerRef.current = window.setTimeout(() => {
        bootstrapTimerRef.current = null
        // A queued callback can still run after clearTimeout; the epoch makes
        // cancellation authoritative.
        if (scheduleEpoch !== bootstrapScheduleEpochRef.current) return
        if (!isActive || !bootstrapAutoRetryRef.current) return
        if (bootstrapGeneration !== sessionGeneration.current) return
        void validateSession()
      }, calculateRetryDelay(nextRetryCount, AUTH_RETRY_BASE_DELAY_MS))
    }

    async function validateSession(): Promise<void> {
      if (!isActive || bootstrapGeneration !== sessionGeneration.current) return
      // Public credential forms render as guests when no access token is
      // stored. This matches the API client's own `isOnAuthPage` definition,
      // so a cookieless visitor never pays an /auth/me -> /auth/refresh probe
      // before the form is usable. A stored (or injected) token still takes the
      // full validation path below, preserving authenticated redirects and
      // clearing a rejected token. A cookie-only session (valid refresh cookie,
      // no stored token) is deliberately treated as a guest on these public
      // forms, exactly like /login and /register; no credential state is read
      // or written and the forms stay CSRF-exempt single-purpose POSTs.
      const isPublicAuthPage = PUBLIC_AUTH_PATHS.has(window.location.pathname)
      if (!getAccessToken() && !window.__COMIC_PILE_ACCESS_TOKEN && isPublicAuthPage) {
        resetBootstrapRetry()
        setAuthState(prev => ({
          ...prev,
          status: 'unauthenticated',
          isLoading: false,
        }))
        return
      }
      
      if (window.__COMIC_PILE_ACCESS_TOKEN) {
        setAccessToken(window.__COMIC_PILE_ACCESS_TOKEN)
        delete window.__COMIC_PILE_ACCESS_TOKEN
      } else if (!getAccessToken()) {
        const storedToken = readStoredAccessToken()
        if (storedToken) {
          setAccessToken(storedToken)
        }
      }

      // No stored credential and no readable session hint: render the guest
      // surface immediately instead of paying a guaranteed-401 probe (#7622).
      if (!getAccessToken() && !hasSessionHint()) {
        resetBootstrapRetry()
        setAuthState(prev => ({
          ...prev,
          status: 'unauthenticated',
          isLoading: false,
        }))
        return
      }

      try {
        await recoverSession(AUTH_BOOTSTRAP_TIMEOUT_MS)
      } catch (error) {
        if (!isActive || bootstrapGeneration !== sessionGeneration.current) return
        if (isDefinitiveAuthenticationFailure(error)) return

        // Recovery owns auth state; bootstrap owns only the bounded retry timer.
        scheduleRetry(error)
      }
    }

    if (authChannel) {
      authChannel.onmessage = (event: MessageEvent<{ type?: string }>) => {
        if (event.data?.type === 'logout') {
          markDefinitivelyUnauthenticated()
        }
      }
    }
    
    void validateSession()
    
    return () => {
      // Leaving this effect (including StrictMode's simulated remount) cancels
      // automatic scheduling. An in-flight recovery is generation-guarded and
      // is shared by the remount through `recoveryPromise`.
      isActive = false
      bootstrapAutoRetryRef.current = false
      bootstrapScheduleEpochRef.current += 1
      cancelBootstrapRetry()
      authChannel?.close()
      if (authChannelRef.current === authChannel) {
        authChannelRef.current = null
      }
    }
  }, [cancelBootstrapRetry, markDefinitivelyUnauthenticated, recoverSession, resetBootstrapRetry])

  useEffect(() => {
    if (authState.status === 'service_unavailable' || authState.status === 'network_error') {
      // The bootstrap/recovery machinery already probes authentication with its
      // own bounded budget. Independent query retries would multiply that load.
      markAuthDegraded()
      return
    }
    if (authState.status === 'authenticated' && markAuthRecovered()) {
      // Resume the queries that failed while degraded once per distinct key.
      void resumeQueriesAfterOutage(client)
    }
  }, [authState.status, client])

  const login = async (accessToken: string) => {
    const generation = ++sessionGeneration.current
    resetBootstrapRetry()
    resetQueryRetryBudget()
    recoveryPromise.current = null
    // A new sign-in starts from the server's current Roll offer: discard any
    // browser-owned pending selection persisted by an earlier session (#7628).
    clearRollPendingSelectionsOnSignIn()
    setAuthState(prev => ({ ...prev, status: 'checking', isLoading: true, user: null }))
    clearSessionCache(client)
    setAccessToken(accessToken)
    try {
      const response = await authApi.me({ skipAuthRedirect: true })
      if (generation !== sessionGeneration.current) return
      setAuthState(prev => ({
        ...prev,
        status: 'authenticated',
        isLoading: false,
        user: response,
        error: null,
        retryCount: 0,
        lastRetryAt: null,
      }))
    } catch (error) {
      if (generation !== sessionGeneration.current) return
      const authError = createAuthError(error)
      // Preserve the freshly issued session only when the hydration failure is
      // positively identified as a transient outage (503 / network). A
      // definitive 401 — or an unclassifiable validation failure — keeps the
      // legacy invalid-credentials behavior: clear the token and log out.
      if (isDefinitiveAuthenticationFailure(error) || authError === null) {
        clearAccessToken()
        clearSessionCache(client)
        setAuthState(prev => ({
          ...prev,
          status: 'unauthenticated',
          isLoading: false,
          user: null,
          error: authError,
        }))
      } else {
        // Preserve session for service/network failures (degraded state)
        setAuthState(prev => ({
          ...prev,
          status: authError?.type === 'service_unavailable' ? 'service_unavailable' : 'network_error',
          isLoading: false,
          error: authError,
          retryCount: prev.retryCount + 1,
          lastRetryAt: Date.now(),
        }))
      }
      throw error
    }
  }

  const logout = () => {
    markDefinitivelyUnauthenticated()
    // Posting on the receiving instance excludes this tab from its own logout.
    authChannelRef.current?.postMessage({ type: 'logout' })
  }

  // Legacy context value for backward compatibility
  const legacyValue: AuthContextLegacyValue = {
    isAuthenticated: authState.status === 'authenticated',
    isLoading: authState.isLoading,
    user: authState.user,
  }

  return (
    <AuthContext.Provider
      value={{
        ...legacyValue,
        authState,
        login,
        logout,
        revalidateSession,
        recoverSession,
        retryAuth,
        clearAuthError,
      }}
    >
      {children}
    </AuthContext.Provider>
  )
}

function ProtectedRoute({ children }: { children: ReactNode }) {
  const { authState } = useAuth()
  const location = useLocation()

  // A pending probe is not a signed-out reader: the pending layout in
  // `declaredRouteElement` already paints the normal app frame (#7685).
  if (authState.status === 'unauthenticated') {
    return <Navigate to="/login" state={{ from: location }} replace />
  }
  
  if (authState.status === 'service_unavailable' || authState.status === 'network_error') {
    // Show the degraded service state instead of redirecting
    return children
  }
  
  return children
}

function PublicRoute({ children }: { children: ReactNode }) {
  const { authState } = useAuth()
  const location = useLocation()
  
  if (authState.isLoading) {
    return <div className="flex min-h-screen items-center justify-center text-center text-[var(--theme-text-dim)]" data-app-shell-ready>Loading...</div>
  }
  
  if (authState.status === 'authenticated') {
    return <Navigate to={location.state?.from?.pathname || '/'} replace />
  }
  
  return children
}

function NotFoundRoute({ children }: { children: ReactNode }) {
  const { authState } = useAuth()
  
  if (authState.isLoading) {
    return <div className="flex min-h-screen items-center justify-center text-center text-[var(--theme-text-dim)]" data-app-shell-ready>Loading...</div>
  }
  
  // For both authenticated and unauthenticated users, show the NotFoundPage
  return children
}

/** Redirect whose target fills `:param` segments from the matched route. */
function ParamRedirect({ to }: { to: string }) {
  const params = useParams()
  const target = to.replace(/:([A-Za-z][\w]*)/g, (_match, name: string) => params[name] ?? '')
  return <Navigate to={target} replace />
}

function RootRoute({ onBugReportSubmit, route, children }: { onBugReportSubmit: BugReportSubmit; route: ComponentRouteDeclaration; children: ReactNode }) {
  const { authState } = useAuth()
  const GuestPage = route.guestKey ? routedComponent(route.guestKey) : null

  // Only a definitively unauthenticated visitor sees the logged-out landing page.
  // Degraded states (service_unavailable/network_error) must keep the authenticated
  // shell so the "your session is still active" recovery overlay stays coherent.
  if (authState.status === 'unauthenticated' && GuestPage) {
    return (
      <PublicLayout onBugReportSubmit={onBugReportSubmit}>
        <GuestPage />
      </PublicLayout>
    )
  }

  return (
    <ProtectedRoute>
      <ServiceUnavailableWrapper>
        <AuthenticatedLayout wide roll onBugReportSubmit={onBugReportSubmit}>
          <Suspense fallback={<RollLoading isRetrying={false} onRetry={() => undefined} />}>{children}</Suspense>
        </AuthenticatedLayout>
      </ServiceUnavailableWrapper>
    </ProtectedRoute>
  )
}

function AuthenticatedLayout({ children, onBugReportSubmit, wide = false, roll = false }: { children: ReactNode; onBugReportSubmit: BugReportSubmit; wide?: boolean; roll?: boolean }) {
  const maxWidthClass = wide ? 'max-w-lg md:max-w-2xl lg:max-w-5xl xl:max-w-[1536px]' : 'max-w-lg md:max-w-2xl lg:max-w-4xl xl:max-w-5xl';
  return (
    <div
      className="min-h-screen md:grid md:grid-cols-[auto_minmax(0,1fr)]"
      data-app-shell-ready
      data-authenticated-shell data-roll-shell={roll || undefined}
    >
      <Navigation onBugReportSubmit={onBugReportSubmit} preserveDegradedShell />
      <main className={`container mx-auto min-w-0 px-3 md:px-4 py-4 md:py-6 ${maxWidthClass} pb-28 md:pb-6`}>
        {children}
      </main>
    </div>
  )
}

function PublicLayout({ children, onBugReportSubmit }: { children: ReactNode; onBugReportSubmit: BugReportSubmit }) {
  return <div className="min-h-screen" data-app-shell-ready data-public-shell><main className="container mx-auto px-3 md:px-4 py-4 md:py-6 max-w-lg md:max-w-3xl lg:max-w-5xl xl:max-w-6xl pb-28">{children}</main><Navigation onBugReportSubmit={onBugReportSubmit} /></div>
}

function RouteChunkPrefetcher({ enabled }: { enabled: boolean }) {
  useRoutePrefetch(enabled)
  return null
}

function declaredRouteElement(
  route: RouteDeclaration,
  submit: BugReportSubmit,
  authState: AuthState,
  ServiceUnavailableWrapper: ComponentType<{ children: ReactNode }>,
  rollPage?: ReactNode,
): ReactNode {
  if (route.kind === 'redirect') {
    return route.redirectTo.includes(':')
      ? <ParamRedirect to={route.redirectTo} />
      : <Navigate to={route.redirectTo} replace />
  }

  const Page = routedComponent(route.key)
  const isAuthenticated = authState.status === 'authenticated'

  // The session probe is still pending: paint the normal signed-in frame with
  // the page's own loading surface. A bare auth message - or the public layout
  // chosen by treating "checking" as signed out - read as signed out on a cold
  // open (#7685). Public credential pages keep their guest-first pending screen.
  if (authState.isLoading) {
    switch (route.layout) {
      case 'root': break
      case 'demo':
        // DemoRollPage paints its own seeding skeleton until the answer
        // arrives, so its guest sign-in CTA cannot flash at a signed-in reader.
        return <AuthenticatedLayout onBugReportSubmit={submit}><Page /></AuthenticatedLayout>
      case 'private':
        return <AuthenticatedLayout onBugReportSubmit={submit}><LoadingSpinner /></AuthenticatedLayout>
      case 'public':
      case 'notFound':
        break
    }
  }

  switch (route.layout) {
    case 'root':
      return (
        <RootRoute onBugReportSubmit={submit} route={route}>
          {rollPage ?? (authState.status === 'checking' ? <RollLoading isRetrying={false} onRetry={() => undefined} /> : <Page />)}
        </RootRoute>
      )
    case 'demo':
      return isAuthenticated
        ? <AuthenticatedLayout onBugReportSubmit={submit}><Page /></AuthenticatedLayout>
        : <PublicRoute><PublicLayout onBugReportSubmit={submit}><Page /></PublicLayout></PublicRoute>
    case 'public':
      return <PublicRoute><PublicLayout onBugReportSubmit={submit}><Page /></PublicLayout></PublicRoute>
    case 'notFound':
      return (
        <NotFoundRoute>
          <PublicLayout onBugReportSubmit={submit}>
            <Page />
          </PublicLayout>
        </NotFoundRoute>
      )
    case 'private':
      return (
        <ProtectedRoute>
          <ServiceUnavailableWrapper>
            <AuthenticatedLayout onBugReportSubmit={submit}>
              <Page />
            </AuthenticatedLayout>
          </ServiceUnavailableWrapper>
        </ProtectedRoute>
      )
  }
}

function AppRoutes({ rollPage }: { rollPage?: ReactNode } = {}) {
  const { submit } = useBugReport()
  const { authState, ServiceUnavailableWrapper } = useAuthDegradedState()
  useScrollRestoration()

  const isAuthenticated = authState.status === 'authenticated'

  return (
    <AmbientWallProvider ownerId={authState.user?.id ?? 0}><Suspense fallback={<div className="text-center text-[var(--theme-text-dim)]">Loading page...</div>}>
      <Seo />
      <RouteChunkPrefetcher enabled={isAuthenticated} />
      <Routes>
        {APP_ROUTES.map(route => (
          <Route
            key={route.path}
            path={route.path}
            element={declaredRouteElement(route, submit, authState, ServiceUnavailableWrapper, rollPage)}
          />
        ))}
      </Routes>
    </Suspense></AmbientWallProvider>
  )
}

function AuthResumeBoundary({ children }: { children: ReactNode }) {
  const { authState, revalidateSession, recoverSession } = useAuth()
  // Keep every open surface consistent when another tab commits read progress
  // (bulk read, undo or restore) without adding a fetch hook (#6159).
  useReaderProgressCrossTabSync(authState.status === 'authenticated')
  return (
    <ResumeRecovery revalidateSession={revalidateSession} recoverSession={recoverSession}>
      {children}
    </ResumeRecovery>
  )
}

function App() {
  return <BrowserRouter><QueryClientProvider client={queryClient}><BugReportRestoreProvider><ToastProvider><AuthProvider><NavCollapseProvider><AuthResumeBoundary><AppRoutes /></AuthResumeBoundary></NavCollapseProvider></AuthProvider></ToastProvider></BugReportRestoreProvider></QueryClientProvider></BrowserRouter>
}

export { AppRoutes, useAuth }
export type { AuthContextValue, AuthContextLegacyValue }
export default App
