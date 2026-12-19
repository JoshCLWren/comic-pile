import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import type { ReactNode } from 'react'
import { MemoryRouter, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { AppRoutes } from '../App'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** A settled signed-out session: the retired route redirects before any auth check. */
function SignedOut({ children }: { children: ReactNode }) {
  const value: AuthContextValue = {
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
  }
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return (
    <QueryClientProvider client={client}>
      <AuthContext.Provider value={value}>
        <NavCollapseProvider>{children}</NavCollapseProvider>
      </AuthContext.Provider>
    </QueryClientProvider>
  )
}

function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location-pathname">{location.pathname}</div>
}

beforeEach(() => {
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

test('redirects the retired analytics route to the root path', async () => {
  render(
    <MemoryRouter initialEntries={['/analytics']}>
      <LocationProbe />
      <AppRoutes />
    </MemoryRouter>,
    { wrapper: SignedOut },
  )

  await waitFor(() => expect(screen.getByTestId('location-pathname')).toHaveTextContent(/^\/$/))
  // The root route is the real one: a settled signed-out visitor lands on it.
  expect(await screen.findByRole('heading', { level: 1 })).toBeInTheDocument()
  expect(ledger.unhandled()).toEqual([])
})
