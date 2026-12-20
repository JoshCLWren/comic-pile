import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import LoginPage from '../pages/LoginPage'
import RegisterPage from '../pages/RegisterPage'
import {
  RETURNING_VISITOR_STORAGE_KEY,
  isReturningVisitor,
  markReturningVisitor,
} from '../utils/returningVisitor'
import api, { AUTH_TOKEN_STORAGE_KEY } from '../services/api'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
const auth = { login: vi.fn<AuthContextValue['login']>() }
let ledger: NetworkLedger | null = null

/** Answer the sign-in and sign-up writes with a fresh access token. */
function installAuthLedger() {
  ledger = installNetworkLedger(api, {
    handlers: {
      'POST /api/v2/auth/login': () => ({ data: { access_token: 'token' } }),
      'POST /api/v2/auth/register': () => ({ data: { access_token: 'token' } }),
    },
  })
}

afterEach(() => {
  if (ledger) {
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    ledger = null
  }
  api.defaults.adapter = originalAdapter
})

function renderRoute(ui: React.ReactElement) {
  // The auth pages only sign the reader in, so the other context members stay unused.
  const value = cast<AuthContextValue>(auth)
  return render(
    <AuthContext.Provider value={value}>
      <MemoryRouter>{ui}</MemoryRouter>
    </AuthContext.Provider>,
  )
}

describe('returning-visitor signal (issue #2754)', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('treats a fresh browser as a first-time visitor', () => {
    expect(isReturningVisitor()).toBe(false)
  })

  it('treats the explicit flag as a returning signal', () => {
    markReturningVisitor()
    expect(localStorage.getItem(RETURNING_VISITOR_STORAGE_KEY)).toBe('1')
    expect(isReturningVisitor()).toBe(true)
  })

  it('treats a stored auth token from a prior session as a returning signal', () => {
    localStorage.setItem(AUTH_TOKEN_STORAGE_KEY, 'prior-session-token')
    expect(isReturningVisitor()).toBe(true)
  })
})

describe('LoginPage auth chrome (issue #2754)', () => {
  beforeEach(() => {
    localStorage.clear()
    auth.login.mockReset()
    installAuthLedger()
  })

  it('welcomes first-time visitors without saying "Welcome Back"', () => {
    renderRoute(<LoginPage />)
    expect(
      screen.getByRole('heading', { name: 'Welcome to Comic Pile' }),
    ).toBeInTheDocument()
    expect(screen.queryByText('Welcome Back')).not.toBeInTheDocument()
    expect(screen.getByText(/start your journey/i)).toBeInTheDocument()
  })

  it('keeps "Welcome Back" for returning visitors', () => {
    markReturningVisitor()
    renderRoute(<LoginPage />)
    expect(screen.getByRole('heading', { name: 'Welcome Back' })).toBeInTheDocument()
    expect(screen.getByText(/continue your journey/i)).toBeInTheDocument()
  })

  it('treats a prior-session token as a returning signal', () => {
    localStorage.setItem(AUTH_TOKEN_STORAGE_KEY, 'prior-session-token')
    renderRoute(<LoginPage />)
    expect(screen.getByRole('heading', { name: 'Welcome Back' })).toBeInTheDocument()
  })

  it('frames the signup entry as first-time, not a return', () => {
    renderRoute(<LoginPage />)
    expect(screen.getByText(/new to comic pile/i)).toBeInTheDocument()
    expect(
      screen.getByRole('link', { name: 'Create an account' }),
    ).toHaveAttribute('href', '/register')
  })

  it('marks the browser as returning after a successful sign-in', async () => {
    auth.login.mockResolvedValueOnce(undefined)
    renderRoute(<LoginPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    await waitFor(() => expect(auth.login).toHaveBeenCalledWith('token'))
    expect(localStorage.getItem(RETURNING_VISITOR_STORAGE_KEY)).toBe('1')
  })
})

describe('RegisterPage auth chrome (issue #2754)', () => {
  beforeEach(() => {
    localStorage.clear()
    auth.login.mockReset()
    installAuthLedger()
  })

  it('reads as a first-time welcome, never a return', () => {
    renderRoute(<RegisterPage />)
    expect(
      screen.getByRole('heading', { name: 'Create Account' }),
    ).toBeInTheDocument()
    expect(screen.getByText(/welcome to comic pile/i)).toBeInTheDocument()
    expect(screen.queryByText('Welcome Back')).not.toBeInTheDocument()
    expect(screen.queryByText(/continue your journey/i)).not.toBeInTheDocument()
  })

  it('marks the browser as returning after a successful sign-up', async () => {
    auth.login.mockResolvedValueOnce(undefined)
    renderRoute(<RegisterPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.change(screen.getByLabelText('Email'), {
      target: { value: 'reader@example.com' },
    })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Create Account' }).closest('form')!)
    await waitFor(() => expect(auth.login).toHaveBeenCalledWith('token'))
    expect(localStorage.getItem(RETURNING_VISITOR_STORAGE_KEY)).toBe('1')
  })

  it('does not render a redundant confirm-password field (issue #2756)', () => {
    renderRoute(<RegisterPage />)
    expect(screen.queryByLabelText('Confirm Password')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Confirm New Password')).not.toBeInTheDocument()
  })
})
