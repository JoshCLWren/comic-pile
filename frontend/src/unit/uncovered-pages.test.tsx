import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const auth = vi.hoisted(() => ({ login: vi.fn() }))
const api = vi.hoisted(() => ({ post: vi.fn() }))

vi.mock('../App', () => ({ useAuth: () => auth }))
vi.mock('../services/api', () => ({ default: api }))

import HelpPage from '../pages/HelpPage'
import LoginPage from '../pages/LoginPage'
import RegisterPage from '../pages/RegisterPage'

function renderRoute(ui: React.ReactElement) {
  return render(<MemoryRouter>{ui}</MemoryRouter>)
}

describe('HelpPage', () => {
  it('renders the complete glossary', () => {
    renderRoute(<HelpPage />)
    expect(screen.getByRole('heading', { name: 'Glossary' })).toBeInTheDocument()
    expect(screen.getAllByTestId('glossary-term')).toHaveLength(18)
    expect(
      screen.getByText(/hard “read this first” requirement/),
    ).toBeInTheDocument()
    expect(screen.getByText('Dependency Builder')).toBeInTheDocument()
  })

  it('defines the reader-facing reading list, continuity and roll vocabulary', () => {
    renderRoute(<HelpPage />)
    for (const term of [
      'Crossover',
      'Reading List',
      'Prerequisite',
      'Reading Order',
      'Blocked',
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
    // Retired Plan vocabulary must not be presented as current product terms.
    for (const retiredTerm of ['Reading Plan', 'Lane', 'Projection']) {
      expect(screen.queryByText(retiredTerm)).not.toBeInTheDocument()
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
      'reading-list',
      'reading-order',
      'dependency-builder',
      'small-sample',
    ]) {
      expect(document.getElementById(id)).not.toBeNull()
    }

    // Retired Reading Plan anchors are gone; old deep links now resolve to the
    // canonical Reading List definition instead of a plan-specific one.
    for (const retiredId of ['reading-plan', 'continuity-plan', 'ordering-mode', 'lane', 'projection']) {
      expect(document.getElementById(retiredId)).toBeNull()
    }
  })
})

describe('LoginPage', () => {
  beforeEach(() => {
    auth.login.mockReset()
    api.post.mockReset()
  })

  it('validates required credentials', () => {
    renderRoute(<LoginPage />)
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(screen.getByText('Username is required')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(screen.getByText('Password is required')).toBeInTheDocument()
    expect(api.post).not.toHaveBeenCalled()
  })

  it('submits passwords shorter than six characters instead of blocking sign-in (#3165)', async () => {
    // The API's UserLoginRequest is deliberately not minimum-gated so accounts
    // created before the register minimum (#3103) can still authenticate. The
    // login form must not refuse those passwords client-side.
    api.post.mockResolvedValueOnce({ access_token: 'token' })
    auth.login.mockResolvedValueOnce(undefined)
    renderRoute(<LoginPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'legacy' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'abc' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    expect(screen.queryByText('Password must be at least 6 characters')).not.toBeInTheDocument()
    await waitFor(() =>
      expect(api.post).toHaveBeenCalledWith('/v2/auth/login', {
        username: 'legacy',
        password: 'abc',
      }),
    )
    await waitFor(() => expect(auth.login).toHaveBeenCalledWith('token'))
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
    expect(api.post).not.toHaveBeenCalled()
  })

  it('logs in successfully through the canonical v2 endpoint and reports API errors', async () => {
    api.post.mockResolvedValueOnce({ access_token: 'token' })
    auth.login.mockResolvedValueOnce(undefined)
    renderRoute(<LoginPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: ' reader ' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    await waitFor(() => expect(auth.login).toHaveBeenCalledWith('token'))
    expect(api.post).toHaveBeenCalledWith('/v2/auth/login', { username: 'reader', password: 'password' })

    api.post.mockRejectedValueOnce(new Error('network'))
    fireEvent.submit(screen.getByRole('button', { name: 'Sign In' }).closest('form')!)
    await waitFor(() => expect(screen.getByText('Login failed. Please try again.')).toBeInTheDocument())
  })
})

describe('RegisterPage', () => {
  beforeEach(() => {
    auth.login.mockReset()
    api.post.mockReset()
  })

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
    expect(api.post).not.toHaveBeenCalled()
  })

  it('registers successfully through the canonical v2 endpoint and reports a generic API failure', async () => {
    api.post.mockResolvedValueOnce({ access_token: 'token' })
    auth.login.mockResolvedValueOnce(undefined)
    renderRoute(<RegisterPage />)
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'reader' } })
    fireEvent.change(screen.getByLabelText('Email'), { target: { value: 'reader@example.com' } })
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'password' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Create Account' }).closest('form')!)
    await waitFor(() => expect(auth.login).toHaveBeenCalledWith('token'))
    expect(api.post).toHaveBeenCalledWith('/v2/auth/register', {
      username: 'reader',
      email: 'reader@example.com',
      password: 'password',
    })

    api.post.mockRejectedValueOnce(new Error('network'))
    fireEvent.submit(screen.getByRole('button', { name: 'Create Account' }).closest('form')!)
    await waitFor(() => expect(screen.getByText('Registration failed. Please try again.')).toBeInTheDocument())
  })
})