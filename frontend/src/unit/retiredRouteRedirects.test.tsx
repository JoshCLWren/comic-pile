/**
 * Retired-route deep-link regressions split out of `App.test.tsx` (#6205).
 *
 * The Identity Inbox page is gone; an old `/identity-inbox` link must land on
 * the canonical Queue maintenance view without mounting any inbox surface or
 * issuing an inbox request. Keeping the assertion in its own suite keeps the
 * baselined `App.test.tsx` within its file-size cap.
 */
import { beforeEach, expect, test, vi } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, useLocation } from 'react-router-dom'

const mockApiGet = vi.fn()

vi.mock('../services/api', () => ({
  default: {
    get: (...args: Parameters<typeof mockApiGet>) => mockApiGet(...args),
    post: vi.fn().mockRejectedValue(Object.assign(new Error('unauthenticated'), {
      isAxiosError: true,
      response: { status: 401 },
    })),
    put: vi.fn(),
    delete: vi.fn(),
    interceptors: {
      request: { use: vi.fn() },
      response: { use: vi.fn() },
    },
  },
  setAccessToken: vi.fn(),
  clearAccessToken: vi.fn(),
  getAccessToken: () => 'test-token',
  readStoredAccessToken: () => null,
  refreshSession: vi.fn().mockRejectedValue(Object.assign(new Error('unauthenticated'), {
    isAxiosError: true,
    response: { status: 401 },
  })),
  isSessionRefreshRejected: () => false,
}))
vi.mock('../pages/QueuePage', () => ({ default: () => <div data-testid="queue-page">Queue</div> }))

import { AppRoutes, AuthProvider } from '../App'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { ToastProvider } from '../contexts/ToastProvider'

beforeEach(() => {
  mockApiGet.mockReset()
  mockApiGet.mockResolvedValue({ username: 'testuser', email: 'test@test.com' })
})

test('retired /identity-inbox deep link lands on Queue without an inbox page', async () => {
  const LocationProbe = () => {
    const location = useLocation()
    return <div data-testid="location-path">{location.pathname}</div>
  }
  render(
    <MemoryRouter initialEntries={['/identity-inbox']}>
      <AuthProvider>
        <BugReportRestoreProvider>
          <ToastProvider>
            <NavCollapseProvider>
              <LocationProbe />
              <AppRoutes />
            </NavCollapseProvider>
          </ToastProvider>
        </BugReportRestoreProvider>
      </AuthProvider>
    </MemoryRouter>,
  )

  await waitFor(() => expect(screen.getByTestId('queue-page')).toBeInTheDocument())
  expect(screen.getByTestId('location-path')).toHaveTextContent('/queue')
  expect(screen.queryByText('Identity Inbox')).not.toBeInTheDocument()
  expect(mockApiGet.mock.calls.some(([url]) => String(url).includes('identity-inbox'))).toBe(false)
})
