import { fireEvent, render as rtlRender, screen, waitFor } from '../test/renderWithQueryClient'
import type { AxiosAdapter } from 'axios'
import type { ReactElement } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import ForgotPasswordPage from '../pages/ForgotPasswordPage'
import LoginPage from '../pages/LoginPage'
import ResetPasswordPage from '../pages/ResetPasswordPage'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const FORGOT = 'POST /api/v2/auth/forgot-password'
const RESET = 'POST /api/v2/auth/reset-password'
const LOGIN = 'POST /api/v2/auth/login'
const ROUTE_BY_URL = new Map([
  ['/v2/auth/forgot-password', FORGOT],
  ['/v2/auth/reset-password', RESET],
  ['/v2/auth/login', LOGIN],
])

const login = vi.fn<AuthContextValue['login']>()

/** A signed-out reader on the public auth pages; only `login` is exercised. */
const signedOut: AuthContextValue = {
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
  login,
  logout: vi.fn(),
  revalidateSession: vi.fn(async () => undefined),
  recoverSession: vi.fn(async () => undefined),
  retryAuth: vi.fn(async () => undefined),
  clearAuthError: vi.fn(),
}

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let forgotReplies: LedgerResponse[]
let resetReplies: LedgerResponse[]
let sent: Array<{ route: string; body: unknown }>

/** The auth writes the pages sent, in order, with their JSON bodies. */
function authWrites(): Array<{ route: string; body: unknown }> {
  return [...sent]
}

beforeEach(() => {
  login.mockReset()
  forgotReplies = []
  resetReplies = []
  sent = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [FORGOT]: () => forgotReplies.shift() ?? { data: { message: 'ok' } },
      [RESET]: () => resetReplies.shift() ?? { data: { message: 'ok' } },
      [LOGIN]: () => ({ data: { access_token: 'fresh-token' } }),
    },
  })
  // SAFETY: installNetworkLedger always installs an axios adapter function.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    const route = config.method === 'post' ? ROUTE_BY_URL.get(String(config.url)) : undefined
    if (route) sent.push({ route, body: JSON.parse(String(config.data)) })
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

function render(ui: ReactElement) {
  return rtlRender(<AuthContext.Provider value={signedOut}>{ui}</AuthContext.Provider>)
}

function renderForgot(initialEntry = '/forgot-password') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <ForgotPasswordPage />
    </MemoryRouter>,
  )
}

function renderReset(initialEntry = '/reset-password') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <ResetPasswordPage />
    </MemoryRouter>,
  )
}

describe('ForgotPasswordPage', () => {
  it('renders the request form and submits the email', async () => {
    renderForgot()

    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'reader@example.com' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))

    await waitFor(() =>
      expect(authWrites()).toEqual([{ route: FORGOT, body: { email: 'reader@example.com' } }]),
    )
    expect(await screen.findByText('Check your email')).toBeInTheDocument()
  })

  it('renders the same acknowledgement for unknown emails', async () => {
    renderForgot()

    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'ghost@example.com' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))

    await waitFor(() => {
      expect(screen.getByText('Check your email')).toBeInTheDocument()
    })
    expect(screen.getByText(/If an account exists for/)).toBeInTheDocument()
  })

  it('validates the email before submitting', () => {
    renderForgot()
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))
    expect(screen.getByText('Email is required')).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'not-an-email' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))
    expect(screen.getByText('Please enter a valid email address')).toBeInTheDocument()
    expect(authWrites()).toEqual([])
  })

  it('reports rate-limit errors without leaking account existence', async () => {
    forgotReplies.push({ status: 429, data: {} })

    renderForgot()
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'reader@example.com' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))

    await waitFor(() => {
      expect(screen.getByText('Too many requests. Please wait a moment and try again.')).toBeInTheDocument()
    })
  })

  it('renders a safe message when the API rejects the request shape', async () => {
    forgotReplies.push({
      status: 422,
      data: { detail: [{ loc: ['body', 'email'], msg: 'value is not a valid email address' }] },
    })

    renderForgot()
    fireEvent.change(screen.getByLabelText('Email'), {
      target: { value: `${'a'.repeat(400)}@example.com` },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Request failed. Please try again.')
    })
  })

  it('announces the error to assistive technology', async () => {
    forgotReplies.push({ status: 429, data: {} })

    renderForgot()
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'reader@example.com' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send Reset Link' }))

    await waitFor(() => expect(screen.getByRole('alert')).toBeInTheDocument())
  })
})

describe('LoginPage password recovery entry point', () => {
  it('exposes a discoverable forgot-password link', () => {
    render(
      <MemoryRouter>
        <LoginPage />
      </MemoryRouter>,
    )

    expect(screen.getByRole('link', { name: 'Forgot password?' })).toHaveAttribute(
      'href',
      '/forgot-password',
    )
  })
})

describe('ResetPasswordPage', () => {
  it('renders a safe invalid-link state when the token is missing', () => {
    renderReset('/reset-password')
    expect(screen.getByText('Invalid Reset Link')).toBeInTheDocument()
    expect(screen.getByText(/This password reset link is invalid/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Request New Reset Link' })).toBeInTheDocument()
  })

  it('submits the new password and shows a success state', async () => {
    renderReset('/reset-password?token=abc123')

    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'newpassword' } })
    fireEvent.change(screen.getByLabelText('Confirm New Password'), { target: { value: 'newpassword' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))

    await waitFor(() =>
      expect(authWrites()).toEqual([
        { route: RESET, body: { token: 'abc123', new_password: 'newpassword' } },
      ]),
    )
    expect(await screen.findByText('Password Reset Successfully')).toBeInTheDocument()
    expect(screen.getByText(/All existing sessions have been revoked/)).toBeInTheDocument()
  })

  it('validates password length and confirmation before submitting', () => {
    renderReset('/reset-password?token=abc123')
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))
    expect(screen.getByText('Password is required')).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'short' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))
    expect(screen.getByText('Password must be at least 6 characters')).toBeInTheDocument()

    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'longerpass' } })
    fireEvent.change(screen.getByLabelText('Confirm New Password'), { target: { value: 'different' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))
    expect(screen.getByText('Passwords do not match')).toBeInTheDocument()
    expect(authWrites()).toEqual([])
  })

  it('renders a safe expired-or-used state for a 400 response', async () => {
    resetReplies.push({ status: 400, data: {} })

    renderReset('/reset-password?token=abc123')
    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'newpassword' } })
    fireEvent.change(screen.getByLabelText('Confirm New Password'), { target: { value: 'newpassword' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))

    await waitFor(() => {
      expect(
        screen.getByText('This reset link has expired or was already used. Please request a new one.'),
      ).toBeInTheDocument()
    })
  })

  it('does not persist the token in any client-side storage', () => {
    renderReset('/reset-password?token=secret-token')
    expect(window.localStorage.getItem('auth_token')).toBeNull()
    expect(window.sessionStorage.getItem('auth_token')).toBeNull()
  })

  it('renders a safe message when the API rejects the request shape', async () => {
    resetReplies.push({
      status: 422,
      data: { detail: [{ loc: ['body', 'token'], msg: 'field required' }] },
    })

    renderReset('/reset-password?token=abc123')
    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'newpassword' } })
    fireEvent.change(screen.getByLabelText('Confirm New Password'), { target: { value: 'newpassword' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Reset failed. Please try again.')
    })
  })

  it('maps a server-supplied invalid-token detail to the safe invalid-link state', async () => {
    resetReplies.push({ status: 422, data: { detail: 'Reset token has already been used.' } })

    renderReset('/reset-password?token=abc123')
    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'newpassword' } })
    fireEvent.change(screen.getByLabelText('Confirm New Password'), { target: { value: 'newpassword' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))

    await waitFor(() => {
      expect(
        screen.getByText('This reset link has expired or was already used. Please request a new one.'),
      ).toBeInTheDocument()
    })
  })
})

describe('post-reset re-login', () => {
  it('returns the reader to username login and signs in with the new password', async () => {
    const reset = renderReset('/reset-password?token=abc123')
    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'newpassword' } })
    fireEvent.change(screen.getByLabelText('Confirm New Password'), { target: { value: 'newpassword' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset Password' }))

    const signInLink = await screen.findByRole('link', { name: 'Sign In with New Password' })
    expect(signInLink).toHaveAttribute('href', '/login')
    expect(screen.getByText(/sign in with your username and new password/i)).toBeInTheDocument()
    reset.unmount()

    login.mockResolvedValueOnce(undefined)
    render(
      <MemoryRouter>
        <LoginPage />
      </MemoryRouter>,
    )

    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'newpassword' } })
    fireEvent.click(screen.getByRole('button', { name: 'Sign In' }))

    await waitFor(() => expect(login).toHaveBeenCalledWith('fresh-token'))
    expect(authWrites()).toEqual([
      { route: RESET, body: { token: 'abc123', new_password: 'newpassword' } },
      { route: LOGIN, body: { username: 'reader', password: 'newpassword' } },
    ])
  })
})
