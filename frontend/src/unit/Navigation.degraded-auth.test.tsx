import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import { AuthProvider } from '../App'
import Navigation from '../components/Navigation'
import { ServiceUnavailableWrapper } from '../hooks/useAuthDegradedState'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { ToastProvider } from '../contexts/ToastProvider'
import { cast } from '../utils/cast'
import { clearAccessToken, setAccessToken } from '../services/api'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width })
  const isMobile = width < 768
  const isTablet = width >= 768 && width < 1024
  const isDesktop = width >= 1024
  const mql = cast<MediaQueryList>({
    matches: !isMobile,
    addListener: vi.fn(),
    removeListener: vi.fn(),
  })
  window.matchMedia = vi.fn((query: string) => {
    if (query === '(max-width: 767px)') return { ...mql, matches: isMobile }
    if (query.includes('min-width: 768px')) return { ...mql, matches: isTablet }
    if (query.includes('min-width: 1024px')) return { ...mql, matches: isDesktop }
    return mql
  })
  window.dispatchEvent(new Event('resize'))
}

function renderNavigation(initialEntry = '/') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <AuthProvider>
        <BugReportRestoreProvider>
          <ToastProvider>
            <NavCollapseProvider>
              <ServiceUnavailableWrapper>
                <Navigation onBugReportSubmit={vi.fn()} preserveDegradedShell />
              </ServiceUnavailableWrapper>
            </NavCollapseProvider>
          </ToastProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </MemoryRouter>,
  )
}

function meHandler(status: number, data?: unknown): HandlerMap['GET /api/v2/auth/me'] {
  return () => ({ status, data })
}

function networkErrorHandler(): HandlerMap['GET /api/v2/auth/me'] {
  return () => {
    throw Object.assign(new Error('Network Error'), {
      isAxiosError: true,
      code: 'ERR_NETWORK',
      response: undefined,
    })
  }
}

describe('Navigation under degraded auth (#7944)', () => {
  beforeEach(() => {
    localStorage.clear()
    setAccessToken('test-token')
    const handlers: HandlerMap = {
      'GET /api/v2/auth/me': meHandler(200, { username: 'reader', email: 'reader@example.com' }),
    }
    transport = installReadingListTransport(handlers)
    // Isolate AuthProvider from the worker-wide BroadcastChannel so a logout
    // broadcast from another test file cannot clear this session mid-test.
    vi.stubGlobal('BroadcastChannel', undefined)
  })

  afterEach(() => {
    transport.restore()
    cleanup()
    clearAccessToken()
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    expect(transport.ledger.unhandled()).toEqual([])
  })

  it('renders the signed-in sidebar when authentication succeeds', async () => {
    setViewport(1440)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByText('reader')).toBeVisible()
      expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeVisible()
    })
    expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'false')
  })

  it('keeps the desktop sidebar mounted during a service_unavailable outage', async () => {
    setViewport(1440)
    transport.handlers['GET /api/v2/auth/me'] = meHandler(503)
    renderNavigation()

    // The dependency failure is observed as a degraded session state.
    await waitFor(() => expect(screen.getByText('Service Unavailable')).toBeInTheDocument())

    // The sidebar must stay mounted; the grid must not collapse or shift.
    const desktopNav = screen.getByRole('navigation', { name: /desktop navigation/i })
    expect(desktopNav).toBeInTheDocument()
    expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    expect(within(desktopNav).getByRole('link', { name: /my comics page/i })).toBeInTheDocument()
  })

  it('keeps the mobile sidebar mounted during a service_unavailable outage', async () => {
    setViewport(375)
    transport.handlers['GET /api/v2/auth/me'] = meHandler(503)
    renderNavigation()

    await waitFor(() => expect(screen.getByText('Service Unavailable')).toBeInTheDocument())

    const mobileNav = screen.getByRole('navigation', { name: /mobile navigation/i })
    expect(mobileNav).toBeInTheDocument()
    expect(within(mobileNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  })

  it('keeps the desktop sidebar mounted during a network_error outage', async () => {
    setViewport(1440)
    transport.handlers['GET /api/v2/auth/me'] = networkErrorHandler()
    renderNavigation()

    await waitFor(() => expect(screen.getByText("Can't reach ComicPile")).toBeInTheDocument())

    const desktopNav = screen.getByRole('navigation', { name: /desktop navigation/i })
    expect(desktopNav).toBeInTheDocument()
    expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  })

  it('recovers normal state without unmounting the sidebar after a transient outage', async () => {
    setViewport(1440)
    const user = userEvent.setup()
    transport.handlers['GET /api/v2/auth/me'] = meHandler(503)
    renderNavigation()

    await waitFor(() => expect(screen.getByText('Service Unavailable')).toBeInTheDocument())
    const desktopNav = screen.getByRole('navigation', { name: /desktop navigation/i })
    expect(desktopNav).toBeInTheDocument()

    // The dependency recovers; retrying the session probe restores the shell.
    transport.handlers['GET /api/v2/auth/me'] = meHandler(200, {
      username: 'reader',
      email: 'reader@example.com',
    })
    await user.click(screen.getByRole('button', { name: /try again/i }))

    await waitFor(() => {
      expect(screen.queryByText('Service Unavailable')).not.toBeInTheDocument()
      expect(within(desktopNav).getByText('reader')).toBeVisible()
    })
    expect(desktopNav).toBeInTheDocument()
  })
})
