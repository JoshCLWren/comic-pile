import { Suspense, useState, useEffect, useCallback, useRef } from 'react'
import type { ReactNode } from 'react'
import { BrowserRouter, Routes, Route, Navigate, useLocation, useParams } from 'react-router-dom'
import { QueryClientProvider, useQueryClient } from '@tanstack/react-query'
import { queryClient } from './query/queryClient'
import { clearSessionCache, resumeQueriesAfterOutage } from './query/cacheEffects'
import {
  markAuthDegraded,
  markAuthRecovered,
  resetQueryRetryBudget,
} from './query/outageRetryBudget'
import { lazyRoute } from './routes/routeModules'
import Seo from './seo/Seo'
import { useRoutePrefetch } from './hooks/useRoutePrefetch'
import Navigation from './components/Navigation'
import type { BugReportReceipt, ReportType } from './components/BugReportModal'
import ResumeRecovery from './components/ResumeRecovery'
import api, {
  clearAccessToken,
  getAccessToken,
  isSessionRefreshRejected,
  readStoredAccessToken,
  refreshSession,
  setAccessToken,
} from './services/api'
import { isDefinitiveAuthenticationFailure, createAuthError, type AuthState, calculateRetryDelay } from './services/authState'
import type { AuthUser } from './types'
import { useBugReport } from './hooks/useBugReport'
import { useScrollRestoration } from './hooks/useScrollRestoration'
import { useReaderProgressCrossTabSync } from './hooks/useReaderProgressCrossTabSync'
import ReadingPlanEditRoute from './pages/ReadingPlanEditRoute'
import { useAuthDegradedState, ServiceUnavailableWrapper } from './hooks/useAuthDegradedState'
import type { DiagnosticData } from './hooks/useDiagnostics'
import { ToastProvider } from './contexts/ToastProvider'
import { BugReportRestoreProvider } from './contexts/BugReportRestoreContext'
import { NavCollapseProvider } from './contexts/NavCollapseContext'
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

const RollPage = lazyRoute('roll')
const QueuePage = lazyRoute('queue')
const ThreadDetailView = lazyRoute('threadDetail')
const CreatorDetailPage = lazyRoute('creatorDetail')
const CreatorComparisonPage = lazyRoute('creatorComparison')
const CreatorShowcasePage = lazyRoute('creatorShowcase')
const CreatorsPage = lazyRoute('creators')
const HistoryPage = lazyRoute('history')
const ReaderStatsPage = lazyRoute('readerStats')
const SessionPage = lazyRoute('session')
const CrossoversPage = lazyRoute('crossovers')
const CrossoverDetailPage = lazyRoute('crossoverDetail')
const ContinuityPlannerPage = lazyRoute('continuityPlanner')
const ContinuityPlansIndexPage = lazyRoute('continuityPlansIndex')
const ReadingPlanDetailPage = lazyRoute('readingPlanDetail')
const ReadingListEditorPage = lazyRoute('readingListEditor')
const CblBrowserPage = lazyRoute('cblBrowser')
const HelpPage = lazyRoute('glossary')
const WhatsNewPage = lazyRoute('whatsNew'); const SearchPage = lazyRoute('search'); const SettingsPage = lazyRoute('settings'); const MorePage = lazyRoute('more')
const LoginPage = lazyRoute('login')
const RegisterPage = lazyRoute('register')
const ForgotPasswordPage = lazyRoute('forgotPassword')
const ResetPasswordPage = lazyRoute('resetPassword')
const DuplicateReconciliationPage = lazyRoute('duplicateReconciliation')
const LandingPage = lazyRoute('landing')
const DemoRollPage = lazyRoute('demoRoll')
const NotFoundPage = lazyRoute('notFound')

export function AuthProvider({ children }: { children: ReactNode }) {
  const client = useQueryClient()
  const sessionGeneration = useRef(0)
  const authChannelRef = useRef<BroadcastChannel | null>(null)
  const [authState, setAuthState] = useState<AuthState>({
    status: 'checking',
    isLoading: true,
    user: null,
    error: null,
    retryCount: 0,
    lastRetryAt: null,
  })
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
    clearSessionCache(client)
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
            throw Object.assign(new Error('Session refresh unavailable'), {
              isAxiosError: true,
              response: { status: 401 },
            })
          }
          // AuthProvider owns this recovery attempt. Suppress the interceptor's
          // automatic refresh so an exhausted retry cannot rotate the cookie twice.
          const validate = () => api.get<AuthUser>('/v2/auth/me', {
            timeout,
            skipAuthRedirect: true,
            skipAuthRefresh: true,
          })
          let response: AuthUser
          try {
            response = await validate()
          } catch (error) {
            if (generation !== sessionGeneration.current) return
            if (!isDefinitiveAuthenticationFailure(error) || isSessionRefreshRejected()) throw error
            await refreshSession({ skipAuthRedirect: true })
            if (generation !== sessionGeneration.current) return
            response = await validate()
          }
          if (generation !== sessionGeneration.current) return
          // A successful recovery ends the outage for this bootstrap
          // generation: a retry scheduled by an older attempt must never fire
          // against the now-healthy session.
          resetBootstrapRetry()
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
    }, [markDefinitivelyUnauthenticated, resetBootstrapRetry])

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
      const isPublicAuthPage =
        window.location.pathname === '/login' ||
        window.location.pathname === '/register' ||
        window.location.pathname === '/forgot-password' ||
        window.location.pathname === '/reset-password'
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
    setAuthState(prev => ({ ...prev, status: 'checking', isLoading: true, user: null }))
    clearSessionCache(client)
    setAccessToken(accessToken)
    try {
      const response = await api.get<AuthUser>('/v2/auth/me', { skipAuthRedirect: true })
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
  
  if (authState.isLoading) {
    return <div className="flex min-h-screen items-center justify-center text-center text-[var(--theme-text-dim)]" data-app-shell-ready>Checking authentication...</div>
  }
  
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

function LegacyThreadsRedirect() {
  const { id } = useParams()
  return <Navigate to={`/thread/${id ?? ''}`} replace />
}

function CrossoversListRedirect() {
  const { search } = useLocation()
  const group = new URLSearchParams(search).get('group')
  if (group) {
    return <Navigate to={`/continuity-plans/events${search}`} replace />
  }
  return <Navigate to="/continuity-plans" replace />
}

function RootRoute({ onBugReportSubmit }: { onBugReportSubmit: BugReportSubmit }) {
  const { authState } = useAuth()

  if (authState.isLoading) {
    return <div className="flex min-h-screen items-center justify-center text-center text-[var(--theme-text-dim)]" data-app-shell-ready>Checking authentication...</div>
  }

  // Only a definitively unauthenticated visitor sees the logged-out landing page.
  // Degraded states (service_unavailable/network_error) must keep the authenticated
  // shell so the "your session is still active" recovery overlay stays coherent.
  if (authState.status === 'unauthenticated') {
    return (
      <PublicLayout onBugReportSubmit={onBugReportSubmit}>
        <LandingPage />
      </PublicLayout>
    )
  }

  return (
    <ProtectedRoute>
      <ServiceUnavailableWrapper>
        <AuthenticatedLayout wide roll onBugReportSubmit={onBugReportSubmit}>
          <RollPage />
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
      <Navigation onBugReportSubmit={onBugReportSubmit} />
      <main className={`container mx-auto min-w-0 px-3 md:px-4 py-4 md:py-6 ${maxWidthClass} pb-28 md:pb-6`}>
        {children}
      </main>
    </div>
  )
}

function PublicLayout({ children, onBugReportSubmit }: { children: ReactNode; onBugReportSubmit: BugReportSubmit }) {
  return <div className="min-h-screen" data-app-shell-ready><main className="container mx-auto px-3 md:px-4 py-4 md:py-6 max-w-lg md:max-w-3xl lg:max-w-5xl xl:max-w-6xl pb-28">{children}</main><Navigation onBugReportSubmit={onBugReportSubmit} /></div>
}

function RouteChunkPrefetcher({ enabled }: { enabled: boolean }) {
  useRoutePrefetch(enabled)
  return null
}

function AppRoutes() {
  const { submit } = useBugReport()
  const { authState, ServiceUnavailableWrapper } = useAuthDegradedState()
  useScrollRestoration()
  
  const isAuthenticated = authState.status === 'authenticated'

  return (
    <Suspense fallback={<div className="text-center text-[var(--theme-text-dim)]">Loading page...</div>}>
      <Seo />
      <RouteChunkPrefetcher enabled={isAuthenticated} />
      <Routes>
        <Route path="/login" element={<PublicRoute><PublicLayout onBugReportSubmit={submit}><LoginPage /></PublicLayout></PublicRoute>} />
        <Route path="/register" element={<PublicRoute><PublicLayout onBugReportSubmit={submit}><RegisterPage /></PublicLayout></PublicRoute>} />
        <Route path="/forgot-password" element={<PublicRoute><PublicLayout onBugReportSubmit={submit}><ForgotPasswordPage /></PublicLayout></PublicRoute>} />
        <Route path="/reset-password" element={<PublicRoute><PublicLayout onBugReportSubmit={submit}><ResetPasswordPage /></PublicLayout></PublicRoute>} />
        <Route path="/demo" element={<PublicRoute><PublicLayout onBugReportSubmit={submit}><DemoRollPage /></PublicLayout></PublicRoute>} />
        <Route path="/rate" element={<Navigate to="/" replace />} />
        <Route path="/analytics" element={<Navigate to="/" replace />} />
        <Route path="/roll" element={<Navigate to="/" replace />} />
        <Route path="/" element={<RootRoute onBugReportSubmit={submit} />} />
        <Route path="/queue" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <QueuePage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/thread/:id" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ThreadDetailView />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/threads/:id" element={<LegacyThreadsRedirect />} />
        <Route path="/creators/compare" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CreatorComparisonPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/creators/showcase" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CreatorShowcasePage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/creators/:creatorKey" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CreatorDetailPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/history" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <HistoryPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/reader-stats" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ReaderStatsPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/sessions/:id" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <SessionPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/creators" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CreatorsPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/crossovers" element={
          <ProtectedRoute>
            <CrossoversListRedirect />
          </ProtectedRoute>
        } />
        <Route path="/crossovers/:group" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CrossoverDetailPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/continuity-plans" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ContinuityPlansIndexPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/continuity-plans/new" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ContinuityPlannerPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/continuity-plans/events" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CrossoversPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/continuity-plans/:id/edit" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ReadingPlanEditRoute legacyEditor={<ContinuityPlannerPage />} />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/continuity-plans/:id" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ReadingPlanDetailPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/reading-lists" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ReadingListEditorPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/reading-lists/:id" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <ReadingListEditorPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/cbl-sources" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <CblBrowserPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/whats-new" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <WhatsNewPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/glossary" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <HelpPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="/search" element={<ProtectedRoute><ServiceUnavailableWrapper><AuthenticatedLayout onBugReportSubmit={submit}><SearchPage /></AuthenticatedLayout></ServiceUnavailableWrapper></ProtectedRoute>} /> <Route path="/settings" element={<ProtectedRoute><ServiceUnavailableWrapper><AuthenticatedLayout onBugReportSubmit={submit}><SettingsPage /></AuthenticatedLayout></ServiceUnavailableWrapper></ProtectedRoute>} /> <Route path="/more" element={<ProtectedRoute><ServiceUnavailableWrapper><AuthenticatedLayout onBugReportSubmit={submit}><MorePage /></AuthenticatedLayout></ServiceUnavailableWrapper></ProtectedRoute>} /> <Route path="/help" element={<Navigate to="/glossary" replace />} />
        <Route path="/duplicate-reconciliation" element={
          <ProtectedRoute>
            <ServiceUnavailableWrapper>
              <AuthenticatedLayout onBugReportSubmit={submit}>
                <DuplicateReconciliationPage />
              </AuthenticatedLayout>
            </ServiceUnavailableWrapper>
          </ProtectedRoute>
        } />
        <Route path="*" element={
          <NotFoundRoute>
            <PublicLayout onBugReportSubmit={submit}>
              <NotFoundPage />
            </PublicLayout>
          </NotFoundRoute>
        } />
      </Routes>
    </Suspense>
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
