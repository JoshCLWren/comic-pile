import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { AxiosAdapter } from 'axios'
import type { ReactElement } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import HelpPage from '../pages/HelpPage'
import LoginPage from '../pages/LoginPage'
import RegisterPage from '../pages/RegisterPage'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const LOGIN = 'POST /api/v2/auth/login'
const REGISTER = 'POST /api/v2/auth/register'

const login = vi.fn<AuthContextValue['login']>()

/** A signed-out reader on a public auth page; only `login` is exercised. */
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
let loginReplies: LedgerResponse[]
let registerReplies: LedgerResponse[]
let sent: Array<{ route: string; body: unknown }>

/** The auth writes the pages actually sent, with their JSON bodies. */
function authWrites(): Array<{ route: string; body: unknown }> {
  return sent.filter(({ route }) => route === LOGIN || route === REGISTER)
}

beforeEach(() => {
  login.mockReset()
  loginReplies = []
  registerReplies = []
  sent = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [LOGIN]: () => loginReplies.shift() ?? { data: { access_token: 'token' } },
      [REGISTER]: () => registerReplies.shift() ?? { data: { access_token: 'token' } },
    },
  })
  // SAFETY: installNetworkLedger always installs an axios adapter function.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    if (config.method === 'post' && (config.url === '/v2/auth/login' || config.url === '/v2/auth/register')) {
      sent.push({
        route: config.url === '/v2/auth/login' ? LOGIN : REGISTER,
        body: JSON.parse(String(config.data)),
      })
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

function renderRoute(ui: ReactElement) {
  return render(
    <MemoryRouter>
      <AuthContext.Provider value={signedOut}>{ui}</AuthContext.Provider>
    </MemoryRouter>,
  )
}

describe('HelpPage', () => {
  it('renders the complete glossary', () => {
    renderRoute(<HelpPage />)
    expect(screen.getByRole('heading', { name: 'Glossary' })).toBeInTheDocument()
    expect(screen.getAllByTestId('glossary-term')).toHaveLength(21)
    expect(
      screen.getByText(/hard “read this first” requirement/),
    ).toBeInTheDocument()
    expect(screen.getByText('Dependency Builder')).toBeInTheDocument()
  })

  it('defines the reader-facing continuity and roll vocabulary', () => {
    renderRoute(<HelpPage />)
    for (const term of [
      'Crossover',
      'Reading Plan',
      'Prerequisite',
      'Lane',
      'Reading Order',
      'Blocked',
      'Projection',
      'Die size',
      'Auto',
      'Series',
      'Ready to read',
      'Pos',
      'Reading mode',
      'Finished series',
      'Small sample',
    ]) {
      expect(screen.getByText(term)).toBeInTheDocument()
    }
  })

  it('defines the creator small-sample indicator with the production threshold', () => {
    renderRoute(<HelpPage />)

    expect(screen.getByText(/fewer than 5 rated comics/)).toBeInTheDocument()
    expect(screen.getByText(/confidence\/context indicator/)).toBeInTheDocument()
    expect(
      screen.getByText(/not a data-quality defect or a new rating-scoring formula/),
    ).toBeInTheDocument()
  })

  it('gives every definition a stable anchor id for cross-linking', () => {
    renderRoute(<HelpPage />)
    for (const id of [
      'series',
      'ready-to-read',
      'roll-pool',
      'auto-adjust',
      'die-size',
      'auto',
      'offset',
      'snoozed',
      'pos',
      'reading-mode',
      'finished-series',
      'prerequisite',
      'dependency-rule',
      'blocked',
      'crossover',
      'reading-plan',
      'continuity-plan',
      'ordering-mode',
      'lane',
      'reading-order',
      'projection',
      'dependency-builder',
      'small-sample',
    ]) {
      expect(document.getElementById(id)).not.toBeNull()
    }
  })
})

describe('LoginPage', () => {
  it('validates required credentials', () => {
    renderRoute(<LoginPage />)
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(screen.getByText('Username is required')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(screen.getByText('Password is required')).toBeInTheDocument()
    expect(authWrites()).toEqual([])
  })

  it('submits passwords shorter than six characters instead of blocking sign-in (#3165)', async () => {
    // The API's UserLoginRequest is deliberately not minimum-gated so accounts
    // created before the register minimum (#3103) can still authenticate. The
    // login form must not refuse those passwords client-side.
    login.mockResolvedValueOnce(undefined)
    renderRoute(<LoginPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'legacy' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'abc' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(screen.queryByText('Password must be at least 6 characters')).not.toBeInTheDocument()
    await waitFor(() =>
      expect(authWrites()).toEqual([
        { route: LOGIN, body: { username: 'legacy', password: 'abc' } },
      ]),
    )
    await waitFor(() => expect(login).toHaveBeenCalledWith('token'))
  })

  it('rejects email-shaped usernames without calling the API', () => {
    renderRoute(<LoginPage />)
    fireEvent.change(screen.getByLabelText('Username'), {
      target: { value: 'reader@example.com' },
    })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(
      screen.getByText('Sign in with your username, not your email.'),
    ).toBeInTheDocument()
    expect(authWrites()).toEqual([])
  })

  it('logs in successfully through the canonical v2 endpoint and reports API errors', async () => {
    login.mockResolvedValueOnce(undefined)
    renderRoute(<LoginPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: ' reader ' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    await waitFor(() => expect(login).toHaveBeenCalledWith('token'))
    expect(authWrites()).toEqual([
      { route: LOGIN, body: { username: 'reader', password: 'password' } },
    ])

    loginReplies.push({ status: 500, data: {} })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    await waitFor(() => expect(screen.getByText('Login failed. Please try again.')).toBeInTheDocument())
  })
})

describe('RegisterPage', () => {
  it('validates registration fields', () => {
    renderRoute(<RegisterPage />)
    const form = screen.getByRole('button', { name: 'Create Account' }).closest('form')!
    fireEvent.submit(form)
    expect(screen.getByText('Username is required')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.submit(form)
    expect(screen.getByText('Email is required')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'invalid' } })
    fireEvent.submit(form)
    expect(screen.getByText('Please enter a valid email address')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'reader@example.com' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'short' } })
    fireEvent.submit(form)
    expect(screen.getByText('Password must be at least 6 characters')).toBeInTheDocument()
  })

  it('rejects email-shaped usernames without calling the API', () => {
    renderRoute(<RegisterPage />)
    const form = screen.getByRole('button', { name: 'Create Account' }).closest('form')!
    fireEvent.change(screen.getByLabelText('Username'), {
      target: { value: 'reader@example.com' },
    })
    fireEvent.change(screen.getByLabelText('Email'), {
      target: { value: 'reader@example.com' },
    })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(form)
    expect(
      screen.getByText("Username cannot contain an '@' character"),
    ).toBeInTheDocument()
    expect(authWrites()).toEqual([])
  })

  it('registers successfully through the canonical v2 endpoint and reports a generic API failure', async () => {
    login.mockResolvedValueOnce(undefined)
    renderRoute(<RegisterPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'reader@example.com' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Create Account' }).closest('form')!)
    await waitFor(() => expect(login).toHaveBeenCalledWith('token'))
    expect(authWrites()).toEqual([
      {
        route: REGISTER,
        body: { username: 'reader', email: 'reader@example.com', password: 'password' },
      },
    ])

    registerReplies.push({ status: 500, data: {} })
    fireEvent.submit(screen.getByRole('button', { name: 'Create Account' }).closest('form')!)
    await waitFor(() => expect(screen.getByText('Registration failed. Please try again.')).toBeInTheDocument())
  })
})