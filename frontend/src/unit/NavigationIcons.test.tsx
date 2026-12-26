import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import Navigation from '../components/Navigation'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { ToastProvider } from '../contexts/ToastProvider'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import { cast } from '../utils/cast'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** A signed-in reader; navigation reads only the auth state and logout. */
const AUTH_VALUE = cast<AuthContextValue>({
  authState: {
    status: 'authenticated',
    isLoading: false,
    user: { id: 1, username: 'testuser', email: 'test@test.com' },
  },
  isAuthenticated: true,
  isLoading: false,
  user: { id: 1, username: 'testuser', email: 'test@test.com' },
  logout: vi.fn(),
})

beforeEach(() => {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: 390,
  })
  window.matchMedia = vi.fn((query: string) => {
    if (query === '(max-width: 767px)') return cast<MediaQueryList>({ matches: true, addListener: vi.fn(), removeListener: vi.fn() })
    if (query.includes('min-width: 768px')) return cast<MediaQueryList>({ matches: false, addListener: vi.fn(), removeListener: vi.fn() })
    if (query.includes('min-width: 1024px')) return cast<MediaQueryList>({ matches: false, addListener: vi.fn(), removeListener: vi.fn() })
    return cast<MediaQueryList>({ matches: false, addListener: vi.fn(), removeListener: vi.fn() })
  })
  window.dispatchEvent(new Event('resize'))
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  // Rendering the navigation chrome sends nothing.
  expect(ledger.requests()).toEqual([])
  api.defaults.adapter = originalAdapter
})

test('renders recognizable icon primitives in the mobile footer', async () => {
  render(
    <MemoryRouter initialEntries={['/']}>
      <AuthContext.Provider value={AUTH_VALUE}>
        <ToastProvider>
          <BugReportRestoreProvider>
            <NavCollapseProvider>
              <Navigation onBugReportSubmit={vi.fn()} />
            </NavCollapseProvider>
          </BugReportRestoreProvider>
        </ToastProvider>
      </AuthContext.Provider>
    </MemoryRouter>,
  )

  const mobileNav = await screen.findByRole('navigation', { name: /mobile navigation/i })
  await waitFor(() => {
    expect(within(mobileNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  })
  expect(within(mobileNav).getByText('Roll')).toBeVisible()
  expect(within(mobileNav).getByText('My Comics')).toBeVisible()
  expect(within(mobileNav).getByText('History')).toBeVisible()
  expect(within(mobileNav).getByText('Lists')).toBeVisible()

  const rollIcon = within(mobileNav).getByRole('link', { name: /roll page/i })
    .querySelector('svg[data-nav-icon="roll"]')
  expect(rollIcon).not.toBeNull()
  expect(rollIcon?.querySelector('rect[rx="4"]')).not.toBeNull()
  expect(rollIcon?.querySelectorAll('circle')).toHaveLength(5)

  const queueIcon = within(mobileNav).getByRole('link', { name: /my comics page/i })
    .querySelector('svg[data-nav-icon="queue"]')
  expect(queueIcon).not.toBeNull()
  expect(queueIcon?.querySelectorAll('circle')).toHaveLength(3)
  expect(queueIcon?.querySelectorAll('path')).toHaveLength(3)

  const historyIcon = within(mobileNav).getByRole('link', { name: /history page/i })
    .querySelector('svg[data-nav-icon="history"]')
  expect(historyIcon?.querySelector('path[d^="M3 12a9 9"]')).not.toBeNull()
  expect(historyIcon?.querySelector('path[d="M12 7v5l4 2"]')).not.toBeNull()

  const listsIcon = within(mobileNav).getByRole('link', { name: /reading lists page/i })
    .querySelector('svg[data-nav-icon="lists"]')
  expect(listsIcon).not.toBeNull()
  expect(listsIcon?.querySelectorAll('path')).toHaveLength(2)

  const moreIcon = within(mobileNav).getByRole('button', { name: /more pages/i })
    .querySelector('svg[data-nav-icon="more"]')
  expect(moreIcon).not.toBeNull()
  expect(moreIcon?.querySelectorAll('circle')).toHaveLength(4)
})
