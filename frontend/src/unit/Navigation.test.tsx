import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { expect, test, afterEach, beforeEach, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import type { AxiosAdapter } from 'axios'
import { AuthProvider } from '../App'
import Navigation from '../components/Navigation'
import { AuthContext } from '../contexts/AuthContext'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { cast } from '../utils/cast'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import { createRouterHarness } from './routerTestHarness'
import api, { getAccessToken, setAccessToken } from '../services/api'
import type { ApiRequestConfig } from '../services/httpClient'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}



/** Mirrors AUTH_BOOTSTRAP_TIMEOUT_MS in App.tsx, which is not exported. */
const AUTH_BOOTSTRAP_TIMEOUT_MS = 15000
const ME = 'GET /api/v2/auth/me'
const LOGOUT = 'POST /api/v2/auth/logout'
const testUser = { username: 'testuser', email: 'test@test.com' }
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
/** Answers for successive `/auth/me` reads; the last one repeats. */
let meAnswers: LedgerResponse[]
let logoutAnswer: LedgerResponse

function answerMe(...responses: LedgerResponse[]) {
  meAnswers = responses
}

function failure(status: number): LedgerResponse {
  return { status, data: { detail: `status ${status}` } }
}

beforeEach(() => {
  const width = 390
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: width,
  })
  const isMobile = width < 768
  const isTablet = width >= 768 && width < 1024
  const isDesktop = width >= 1024
  window.matchMedia = vi.fn((query: string) => {
    if (query === '(max-width: 767px)') return cast<MediaQueryList>({ matches: isMobile, addListener: vi.fn(), removeListener: vi.fn() })
    if (query.includes('min-width: 768px')) return cast<MediaQueryList>({ matches: isTablet, addListener: vi.fn(), removeListener: vi.fn() })
    if (query.includes('min-width: 1024px')) return cast<MediaQueryList>({ matches: isDesktop, addListener: vi.fn(), removeListener: vi.fn() })
    return cast<MediaQueryList>({ matches: true, addListener: vi.fn(), removeListener: vi.fn() })
  })
  window.dispatchEvent(new Event('resize'))
  setAccessToken('test-token')
  meAnswers = [{ data: testUser }]
  logoutAnswer = { status: 204 }
  ledger = installNetworkLedger(api, {
    handlers: {
      [ME]: () => (meAnswers.length > 1 ? meAnswers.shift() : meAnswers[0]),
      [LOGOUT]: () => logoutAnswer,
      'POST /api/v2/auth/refresh': () => failure(401),
      'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'csrf' } }),
    },
  })
})

afterEach(() => {
  expect(ledger.unhandled()).toEqual([])
  api.defaults.adapter = originalAdapter
  setAccessToken(null)
})

const renderWithAuth = (initialEntry = '/') => {
  const { wrapper: RouterWrapper } = createRouterHarness([initialEntry]);
  return renderWithToast(
    <RouterWrapper>
      <AuthProvider>
        <BugReportRestoreProvider>
          <NavCollapseProvider>
            <Navigation onBugReportSubmit={vi.fn()} />
          </NavCollapseProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </RouterWrapper>
  )
}

const renderWithoutAuth = () => {
  answerMe(failure(401))
  const { wrapper: RouterWrapper } = createRouterHarness(['/']);
  return renderWithToast(
    <RouterWrapper>
      <AuthProvider>
        <BugReportRestoreProvider>
          <NavCollapseProvider>
            <Navigation onBugReportSubmit={vi.fn()} />
          </NavCollapseProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </RouterWrapper>
  )
}

function setDesktopViewport() {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 })
  window.matchMedia = vi.fn((query: string) => {
    if (query === '(max-width: 767px)') return cast<MediaQueryList>({ matches: false, addListener: vi.fn(), removeListener: vi.fn() })
    if (query.includes('min-width: 768px') && query.includes('max-width')) return cast<MediaQueryList>({ matches: false, addListener: vi.fn(), removeListener: vi.fn() })
    if (query.includes('min-width: 1024px')) return cast<MediaQueryList>({ matches: true, addListener: vi.fn(), removeListener: vi.fn() })
    return cast<MediaQueryList>({ matches: true, addListener: vi.fn(), removeListener: vi.fn() })
  })
  window.dispatchEvent(new Event('resize'))
}

test('renders retained navigation links when authenticated', async () => {
  renderWithAuth()

  await waitFor(() => {
    const mobileNav = screen.getByRole('navigation', { name: /mobile navigation/i })
    expect(within(mobileNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  })
  const mobileNav = screen.getByRole('navigation', { name: /mobile navigation/i })
  expect(within(mobileNav).getByRole('link', { name: /my comics page/i })).toBeInTheDocument()
  expect(within(mobileNav).getByRole('link', { name: /history page/i })).toBeInTheDocument()
  expect(within(mobileNav).getByRole('link', { name: /reading lists page/i })).toBeInTheDocument()
  expect(within(mobileNav).getByText('Roll')).toBeVisible()
  expect(within(mobileNav).getByText('My Comics')).toBeVisible()
  expect(within(mobileNav).getByText('History')).toBeVisible()
  const mobileLists = within(mobileNav).getByRole('link', { name: /reading lists page/i })
  expect(mobileLists).toHaveTextContent('Lists')
  expect(mobileLists).toHaveAttribute('href', '/reading-lists')
  const desktopNav = screen.getByRole('navigation', { name: /desktop navigation/i })
  expect(within(desktopNav).getByRole('link', { name: /reading lists page/i })).toHaveTextContent('Reading Lists')
  expect(within(mobileNav).queryByText('Crossovers')).not.toBeInTheDocument()
  expect(within(mobileNav).getByText('More')).toBeVisible()
  expect(within(mobileNav).queryByRole('link', { name: /analytics page/i })).not.toBeInTheDocument()
})

test.each([
  ['/', 'Roll page'],
  ['/queue', 'My Comics page'],
  ['/history', 'History page'],
  ['/reading-lists', 'Reading Lists page'],
])('marks the correct mobile link as current on %s', async (path, name) => {
  renderWithAuth(path)
  const mobileNav = await screen.findByRole('navigation', { name: /mobile navigation/i })
  const activeLink = within(mobileNav).getByRole('link', { name })
  expect(activeLink).toHaveAttribute('aria-current', 'page')
  expect(activeLink).toHaveClass('active')
  expect(mobileNav.querySelectorAll('.nav-item.active')).toHaveLength(1)
})

test('offers no retired Reading Plans entry in the More tray', async () => {
  renderWithAuth()
  const user = userEvent.setup()
  await user.click(await screen.findByRole('button', { name: /more pages/i }))
  const moreNavigation = screen.getByRole('navigation', { name: /more pages/i })
  expect(within(moreNavigation).queryByRole('link', { name: /Reading Plans/i })).toBeNull()
  expect(within(moreNavigation).queryByRole('link', { name: /Reading Lists page/i })).toBeNull()
})

test('marks More as the only active destination on submenu routes', async () => {
  renderWithAuth('/glossary')

  const moreButton = await screen.findByRole('button', { name: /more pages/i })
  expect(moreButton).toHaveClass('active')
  expect(document.querySelectorAll('.nav-item.active')).toHaveLength(1)
})

test('dismisses the More tray only when tapping outside it', async () => {
  renderWithAuth()
  const user = userEvent.setup()
  const moreButton = await screen.findByRole('button', { name: /more pages/i })

  await user.click(moreButton)
  const moreNavigation = screen.getByRole('navigation', { name: /more pages/i })
  expect(moreButton).toHaveAttribute('aria-expanded', 'true')

  fireEvent.pointerDown(within(moreNavigation).getByRole('link', { name: /glossary/i }))
  expect(moreNavigation).toBeInTheDocument()
  expect(moreButton).toHaveAttribute('aria-expanded', 'true')

  fireEvent.pointerDown(moreButton)
  expect(moreNavigation).toBeInTheDocument()
  expect(moreButton).toHaveAttribute('aria-expanded', 'true')

  fireEvent.pointerDown(document.body)
  await waitFor(() => expect(moreButton).toHaveAttribute('aria-expanded', 'false'))
  expect(screen.queryByRole('navigation', { name: /more pages/i })).not.toBeInTheDocument()
})

test('does not render when not authenticated', async () => {
  const { container } = renderWithoutAuth()

  await waitFor(() => {
    expect(container).toBeEmptyDOMElement()
  })
})

test('puts the mobile Sign out action inside More', async () => {
  renderWithAuth()
  const user = userEvent.setup()

  expect(screen.queryByRole('button', { name: /sign out/i })).not.toBeInTheDocument()
  await user.click(await screen.findByRole('button', { name: /more pages/i }))
  expect(screen.getByRole('button', { name: /sign out/i })).toBeInTheDocument()
})

test('shows loading and non-auth failure states and logs out gracefully', async () => {
  answerMe({ data: { username: 'user', email: 'user@example.com' } }, failure(503))
  const { wrapper: RouterWrapper } = createRouterHarness(['/queue']);
  renderWithToast(
    <RouterWrapper>
      <AuthProvider>
        <BugReportRestoreProvider>
          <NavCollapseProvider>
            <Navigation onBugReportSubmit={vi.fn()} />
          </NavCollapseProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </RouterWrapper>,
  )
  const user = userEvent.setup()
  await user.click(await screen.findByRole('button', { name: /more pages/i }))
  logoutAnswer = failure(503)
  await user.click(screen.getByRole('button', { name: /sign out/i }))
  await waitFor(() => expect(getAccessToken()).toBeNull())
  expect(ledger.requests().filter(request => request.method === 'POST').map(request => request.path))
    .toEqual(['/api/v2/auth/logout'])

})

test('does not make a redundant /auth/me call after AuthProvider resolves user', async () => {
  const meRequests: Array<{
    timeout: number | undefined
    skipAuthRedirect: boolean | undefined
    skipAuthRefresh: boolean | undefined
  }> = []
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.url === '/v2/auth/me') {
      const requestConfig: ApiRequestConfig = config
      meRequests.push({
        timeout: requestConfig.timeout,
        skipAuthRedirect: requestConfig.skipAuthRedirect,
        skipAuthRefresh: requestConfig.skipAuthRefresh,
      })
    }
    return ledgerAdapter(config)
  }
  renderWithAuth()
  
  await waitFor(() => {
    expect(screen.getByRole('navigation', { name: /desktop navigation/i })).toBeInTheDocument()
  })
  
  // Navigation should not make its own /auth/me call; only AuthProvider does
  // AuthProvider also calls /v2/users/me/preferences via fetchAndApplyPersistedTheme,
  // so we count only the /v2/auth/me calls.
  const authMeCalls = ledger.requests().filter(request => `${request.method} ${request.path}` === ME)
  expect(authMeCalls).toHaveLength(1)
  expect(authMeCalls[0]?.authenticated).toBe(true)
  expect(meRequests).toEqual([{ timeout: AUTH_BOOTSTRAP_TIMEOUT_MS, skipAuthRedirect: true, skipAuthRefresh: true }])
})

test('clears authentication when AuthProvider bootstrap returns unauthorized', async () => {
  answerMe(failure(401))
  const { wrapper: RouterWrapper } = createRouterHarness(['/']);
  renderWithToast(
    <RouterWrapper>
      <AuthProvider>
        <BugReportRestoreProvider>
          <NavCollapseProvider>
            <Navigation onBugReportSubmit={vi.fn()} />
          </NavCollapseProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </RouterWrapper>,
  )
  await waitFor(() => expect(getAccessToken()).toBeNull())
})

test('falls back to an empty username when the user profile omits it', async () => {
  // L43 `setUsername(user.username || '')` — username falsy
  answerMe({ data: { username: '', email: 'empty@test.com' } })
  const { wrapper: RouterWrapper2 } = createRouterHarness(['/']);
  renderWithToast(
    <RouterWrapper2>
      <AuthProvider>
        <BugReportRestoreProvider>
          <NavCollapseProvider>
            <Navigation onBugReportSubmit={vi.fn()} />
          </NavCollapseProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </RouterWrapper2>,
  )
  await waitFor(() => expect(screen.getByRole('button', { name: /more pages/i })).toBeInTheDocument())
  // empty username is falsy, so no username span is rendered for it
  expect(screen.queryByText('testuser')).not.toBeInTheDocument()
})

test('renders desktop navigation sections on a desktop viewport', async () => {
  setDesktopViewport()
  renderWithAuth()

  const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
  await waitFor(() => {
    expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  })
  expect(within(desktopNav).getByRole('link', { name: /my comics page/i })).toBeInTheDocument()
  expect(within(desktopNav).getByRole('link', { name: /reading lists page/i })).toBeInTheDocument()
  expect(within(desktopNav).getByRole('link', { name: /history page/i })).toBeInTheDocument()
  expect(within(desktopNav).getByRole('link', { name: /creators page/i })).toBeInTheDocument()
  expect(within(desktopNav).getByRole('link', { name: /search page/i })).toBeInTheDocument()
  expect(within(desktopNav).getByRole('link', { name: /settings page/i })).toBeInTheDocument()
  expect(within(desktopNav).queryByRole('button', { name: /more pages/i })).not.toBeInTheDocument()
})

test('puts every secondary destination directly in the desktop sidebar with no More entry (#6886)', async () => {
  setDesktopViewport()
  renderWithAuth()

  const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
  await waitFor(() => {
    expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  })
  const expected: Array<[RegExp, string]> = [
    [/settings page/i, '/settings'],
    [/what's new page/i, '/whats-new'],
    [/glossary page/i, '/glossary'],
  ]
  for (const [name, href] of expected) {
    expect(within(desktopNav).getByRole('link', { name })).toHaveAttribute('href', href)
  }
  expect(within(desktopNav).queryByRole('link', { name: /^more page$/i })).not.toBeInTheDocument()
  expect(within(desktopNav).queryByText(/^more$/i)).not.toBeInTheDocument()
  // #3678 retired Reading Plans, so the sidebar offers no plan destination.
  expect(within(desktopNav).queryByRole('link', { name: /reading plans page/i })).not.toBeInTheDocument()
  // #7001 retired duplicate reconciliation, so the sidebar offers no such destination.
  expect(within(desktopNav).queryByRole('link', { name: /duplicate reconciliation page/i })).not.toBeInTheDocument()
  // CBL sources live in Reading Lists → Discover, so no redundant Manage entry remains.
  expect(within(desktopNav).queryByRole('link', { name: /cbl sources page/i })).not.toBeInTheDocument()
  expect(within(desktopNav).queryByText(/^manage$/i)).not.toBeInTheDocument()
})

test('marks Reading Lists current on the retained /cbl-sources deep link', async () => {
  setDesktopViewport()
  renderWithAuth('/cbl-sources')

  const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
  const listsLink = await within(desktopNav).findByRole('link', { name: /reading lists page/i })
  expect(listsLink).toHaveAttribute('aria-current', 'page')
  expect(desktopNav.querySelectorAll('[aria-current="page"]')).toHaveLength(1)
  expect(within(desktopNav).queryByRole('link', { name: /cbl sources page/i })).not.toBeInTheDocument()
})

test('keeps What’s New directly reachable from the desktop toolbar', async () => {
  setDesktopViewport()
  renderWithAuth('/whats-new')

  const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
  const whatsNewLink = within(desktopNav).getByRole('link', { name: /what's new page/i })

  expect(whatsNewLink).toHaveAttribute('href', '/whats-new')
  expect(whatsNewLink).toHaveAttribute('aria-current', 'page')
  expect(whatsNewLink).toHaveTextContent("What's New")
  expect(desktopNav.querySelectorAll('[aria-current="page"]')).toHaveLength(1)
})

test('keeps navigation mounted during transient auth degradation when the session user is not yet known (#7944)', () => {
  setDesktopViewport()
  for (const status of ['service_unavailable', 'network_error'] as const) {
    const { wrapper: RouterWrapper } = createRouterHarness(['/'])
    const { unmount } = renderWithToast(
      <RouterWrapper>
        <AuthContext.Provider
          value={{
            authState: {
              status,
              isLoading: false,
              user: null,
              error: { type: status === 'network_error' ? 'network' : 'service_unavailable', message: 'temporary' },
              retryCount: 1,
              lastRetryAt: 1_700_000_000_000,
            },
            isAuthenticated: false,
            isLoading: false,
            user: null,
            login: vi.fn(),
            logout: vi.fn(),
            revalidateSession: vi.fn(),
            recoverSession: vi.fn(),
            retryAuth: vi.fn(),
            clearAuthError: vi.fn(),
          }}
        >
          <BugReportRestoreProvider>
            <NavCollapseProvider>
              <Navigation onBugReportSubmit={vi.fn()} preserveDegradedShell />
            </NavCollapseProvider>
          </BugReportRestoreProvider>
        </AuthContext.Provider>
      </RouterWrapper>,
    )

    const desktopNav = screen.getByRole('navigation', { name: /desktop navigation/i })
    expect(desktopNav).toBeInTheDocument()
    expect(screen.getByRole('navigation', { name: /mobile navigation/i })).toBeInTheDocument()
    expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    unmount()
  }
})

test('hides navigation only for a definitively unauthenticated session (#7944)', () => {
  setDesktopViewport()
  const { wrapper: RouterWrapper } = createRouterHarness(['/'])
  renderWithToast(
    <RouterWrapper>
      <AuthContext.Provider
        value={{
          authState: {
            status: 'unauthenticated',
            isLoading: false,
            user: null,
            error: null,
            retryCount: 0,
            lastRetryAt: null,
          },
          isAuthenticated: false,
          isLoading: false,
          user: null,
          login: vi.fn(),
          logout: vi.fn(),
          revalidateSession: vi.fn(),
          recoverSession: vi.fn(),
          retryAuth: vi.fn(),
          clearAuthError: vi.fn(),
        }}
      >
        <BugReportRestoreProvider>
          <NavCollapseProvider>
            <Navigation onBugReportSubmit={vi.fn()} />
          </NavCollapseProvider>
        </BugReportRestoreProvider>
      </AuthContext.Provider>
    </RouterWrapper>,
  )

  expect(screen.queryByRole('navigation', { name: /desktop navigation/i })).not.toBeInTheDocument()
  expect(screen.queryByRole('navigation', { name: /mobile navigation/i })).not.toBeInTheDocument()
})

