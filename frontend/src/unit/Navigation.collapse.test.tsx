import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import { AuthProvider } from '../App'
import Navigation from '../components/Navigation'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { ToastProvider } from '../contexts/ToastProvider'
import { cast } from '../utils/cast'
import { clearAccessToken, setAccessToken } from '../services/api'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

const STORAGE_KEY = 'comic-pile-nav-collapsed'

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
              <Navigation onBugReportSubmit={vi.fn()} />
            </NavCollapseProvider>
          </ToastProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </MemoryRouter>,
  )
}

describe('navigation collapse behavior (#2285)', () => {
  beforeEach(() => {
    localStorage.clear()
    setAccessToken('test-token')
    const handlers: HandlerMap = {
      'GET /api/v2/auth/me': () => ({ data: { username: 'reader', email: 'reader@example.com' } }),
    }
    transport = installReadingListTransport(handlers)
    // Isolate AuthProvider from the worker-wide BroadcastChannel so a logout
    // broadcast from another test file cannot clear this session mid-test.
    vi.stubGlobal('BroadcastChannel', undefined)
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    cleanup()
    transport.restore()
    clearAccessToken()
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    expect(unhandled).toEqual([])
  })

  it('shows a compact rail on tablet portrait widths without an expand toggle', async () => {
    setViewport(820)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    })
    expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'true')
    expect(within(desktopNav).queryByRole('button', { name: /expand navigation/i })).not.toBeInTheDocument()
    expect(within(desktopNav).queryByRole('button', { name: /collapse navigation/i })).not.toBeInTheDocument()
  })

  it('defaults to the expanded sidebar on wide desktop', async () => {
    setViewport(1440)
    renderNavigation()

    // The authenticated sidebar can rerender after the navigation first appears.
    // Verify the expanded state and labels together on the settled DOM.
    await waitFor(() => {
      const desktopNav = screen.getByRole('navigation', { name: /desktop navigation/i })
      const nav = within(desktopNav)
      expect(nav.getByText('reader')).toBeVisible()
      expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'false')
      expect(nav.getByRole('button', { name: /collapse navigation/i })).toHaveAttribute(
        'aria-expanded',
        'true',
      )
      expect(nav.getByText('Roll')).toBeVisible()
      expect(nav.getByText('My Comics')).toBeVisible()
    })
  })

  it('reclaims the full 288px by default only on desktop while keeping labels compact on the rail', async () => {
    setViewport(800)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    })
    expect(within(desktopNav).queryByText('Roll')).not.toBeInTheDocument()
    expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toHaveAttribute(
      'title',
      'Roll',
    )
    expect(within(desktopNav).getByRole('link', { name: /my comics page/i })).toHaveAttribute(
      'title',
      'My Comics',
    )
  })

  it('toggles the desktop sidebar and persists the choice to localStorage', async () => {
    setViewport(1440)
    const user = userEvent.setup()
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await screen.findByText('reader', { exact: true })

    for (const [name, expected] of [
      [/collapse navigation/i, 'true'],
      [/expand navigation/i, 'false'],
    ] as const) {
      const toggle = within(desktopNav).getByRole('button', { name })
      await user.click(toggle)
      await waitFor(() => {
        expect(desktopNav).toHaveAttribute('data-nav-collapsed', expected)
        expect(localStorage.getItem(STORAGE_KEY)).toBe(expected)
      })
    }
  })

  it('restores a persisted choice even when the viewport default disagrees', async () => {
    localStorage.setItem(STORAGE_KEY, 'true')
    setViewport(1440)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByRole('button', { name: /expand navigation/i }))
        .toBeInTheDocument()
    })
    expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'true')
  })

  it('keeps tablet as a compact rail even when desktop preference is expanded', async () => {
    localStorage.setItem(STORAGE_KEY, 'false')
    setViewport(800)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    })
    expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'true')
    expect(within(desktopNav).queryByRole('button', { name: /collapse navigation/i })).not.toBeInTheDocument()
  })

  it('gives compact rail default on tablet with no stored preference', async () => {
    localStorage.clear()
    setViewport(800)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    })
    expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'true')
    expect(within(desktopNav).queryByRole('button', { name: /expand navigation/i })).not.toBeInTheDocument()
  })

  it('keeps identity and logout reachable inside the compact rail', async () => {
    setViewport(800)
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    await waitFor(() => {
      expect(within(desktopNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
    })

    expect(within(desktopNav).getByRole('button', { name: /log out/i })).toBeInTheDocument()
    expect(within(desktopNav).queryByRole('group', { name: /appearance/i })).toBeNull()
    expect(desktopNav.querySelectorAll('[data-theme]')).toHaveLength(0)
  })

  it('toggles the desktop sidebar with the keyboard', async () => {
    setViewport(1440)
    const user = userEvent.setup()
    renderNavigation()

    const desktopNav = await screen.findByRole('navigation', { name: /desktop navigation/i })
    const toggle = await within(desktopNav).findByRole('button', { name: /collapse navigation/i })

    toggle.focus()
    await user.keyboard('{Enter}')

    expect(desktopNav).toHaveAttribute('data-nav-collapsed', 'true')
    expect(localStorage.getItem(STORAGE_KEY)).toBe('true')
  })
})