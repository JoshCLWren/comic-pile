import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RegisterPage from '../pages/RegisterPage'
import api from '../services/api'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

beforeEach(() => {
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  // The signup copy is static: rendering the page sends nothing.
  expect(ledger.requests()).toEqual([])
  api.defaults.adapter = originalAdapter
})

function renderRoute(ui: React.ReactElement) {
  // The register page only signs the reader in, so the other context members stay unused.
  const value = cast<AuthContextValue>({ login: vi.fn() })
  return render(
    <AuthContext.Provider value={value}>
      <MemoryRouter>{ui}</MemoryRouter>
    </AuthContext.Provider>,
  )
}

describe('RegisterPage signup copy (issue #2756)', () => {
  it('explains that username is the sign-in identifier, not email', () => {
    renderRoute(<RegisterPage />)
    expect(
      screen.getByText((content) => content.includes('What you use to sign in.')),
    ).toBeInTheDocument()
  })

  it('explains that email is recovery/contact identity, never the sign-in method', () => {
    renderRoute(<RegisterPage />)
    expect(
      screen.getByText((content) =>
        content.includes('Recovery and contact identity') &&
          content.includes('never to sign in'),
      ),
    ).toBeInTheDocument()
  })

  it('states the password policy next to the password field', () => {
    renderRoute(<RegisterPage />)
    expect(screen.getByText('Minimum 6 characters.')).toBeInTheDocument()
  })

  it('does not render a redundant confirm-password field', () => {
    renderRoute(<RegisterPage />)
    expect(screen.queryByLabelText('Confirm Password')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Confirm New Password')).not.toBeInTheDocument()
    expect(screen.queryByPlaceholderText('Re-enter password')).not.toBeInTheDocument()
  })

  it('keeps username, email, and password as the only identity fields', () => {
    renderRoute(<RegisterPage />)
    expect(screen.getByLabelText('Username')).toBeInTheDocument()
    expect(screen.getByLabelText('Email')).toBeInTheDocument()
    expect(screen.getByLabelText('Password')).toBeInTheDocument()
  })

  it('associates each visible helper copy with its field for assistive tech', () => {
    renderRoute(<RegisterPage />)
    for (const field of ['Username', 'Email', 'Password']) {
      expect(screen.getByLabelText(field)).toHaveAccessibleDescription()
    }
    expect(screen.getByLabelText('Username')).toHaveAccessibleDescription('What you use to sign in.')
    expect(screen.getByLabelText('Password')).toHaveAccessibleDescription('Minimum 6 characters.')
  })
})
