import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import LoginPage from '../pages/LoginPage'
import api from '../services/api'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { installNetworkLedger, type LedgerHandler, type NetworkLedger } from '../test/network-budget/requestLedger'

const LOGIN = 'POST /api/v2/auth/login'
const originalAdapter = api.defaults.adapter
const auth = { login: vi.fn<AuthContextValue['login']>() }
let ledger: NetworkLedger
let loginAnswer: LedgerHandler
let loginBodies: unknown[]

function renderRoute(ui: React.ReactElement) {
  // The login page only signs the reader in, so the other context members stay unused.
  const value = cast<AuthContextValue>(auth)
  return render(
    <AuthContext.Provider value={value}>
      <MemoryRouter>{ui}</MemoryRouter>
    </AuthContext.Provider>,
  )
}

function fillAndSubmit(username: string, password: string) {
  fireEvent.change(screen.getByLabelText('Username'), { target: { value: username } })
  fireEvent.change(screen.getByLabelText('Password'), { target: { value: password } })
  fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
}

describe('LoginPage Email Validation', () => {
  beforeEach(() => {
    localStorage.clear()
    auth.login.mockReset()
    auth.login.mockResolvedValue(undefined)
    loginBodies = []
    loginAnswer = () => ({ data: { access_token: 'mock-token' } })
    ledger = installNetworkLedger(api, { handlers: { [LOGIN]: request => loginAnswer(request) } })
    // SAFETY: the ledger installs an axios adapter on the client it is given.
    const ledgerAdapter = api.defaults.adapter as AxiosAdapter
    api.defaults.adapter = config => {
      if (config.url === '/v2/auth/login') loginBodies.push(JSON.parse(String(config.data)))
      return ledgerAdapter(config)
    }
  })

  afterEach(() => {
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('should show error when email-shaped username is submitted', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('reader@example.com', 'password123')
    expect(screen.getByText('Sign in with your username, not your email.')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should show error for email with multiple @ symbols', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('user@name@domain.com', 'password123')
    expect(screen.getByText('Sign in with your username, not your email.')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should reject username with @ in the middle', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('user@home', 'password123')
    expect(screen.getByText('Sign in with your username, not your email.')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should allow username without @ symbol', async () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('validusername', 'password123')
    expect(
      screen.queryByText('Sign in with your username, not your email.'),
    ).not.toBeInTheDocument()
    await waitFor(() =>
      expect(loginBodies).toEqual([
        expect.objectContaining({ username: 'validusername', password: 'password123' }),
      ]),
    )
  })

  it('should show error for email with spaces', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('user name@example.com', 'password123')
    expect(screen.getByText('Sign in with your username, not your email.')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should show error for email with special characters', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('user+tag@example.com', 'password123')
    expect(screen.getByText('Sign in with your username, not your email.')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should handle empty username field', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('', 'password123')
    expect(screen.getByText('Username is required')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should handle empty password field', () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('testuser', '')
    expect(screen.getByText('Password is required')).toBeInTheDocument()
    expect(loginBodies).toEqual([])
  })

  it('should handle API error for invalid credentials', async () => {
    loginAnswer = () => ({ status: 401, data: {} })
    renderRoute(<LoginPage />)
    fillAndSubmit('testuser', 'wrongpassword')
    await waitFor(() => {
      expect(screen.getByText('Invalid username or password')).toBeInTheDocument()
    })
  })

  it('should handle network error', async () => {
    loginAnswer = () => {
      throw new Error('Network Error')
    }
    renderRoute(<LoginPage />)
    fillAndSubmit('testuser', 'password123')
    await waitFor(() => {
      expect(screen.getByText('Login failed. Please try again.')).toBeInTheDocument()
    })
  })

  it('should clear error when valid input is resubmitted', async () => {
    renderRoute(<LoginPage />)
    fillAndSubmit('reader@example.com', 'password123')
    expect(screen.getByText('Sign in with your username, not your email.')).toBeInTheDocument()
    fillAndSubmit('validuser', 'password123')
    expect(
      screen.queryByText('Sign in with your username, not your email.'),
    ).not.toBeInTheDocument()
    await waitFor(() => expect(loginBodies).toHaveLength(1))
  })
})
