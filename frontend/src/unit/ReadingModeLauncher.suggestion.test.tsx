import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import type { AxiosAdapter, AxiosResponse } from 'axios'
import type { ComponentType } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { ReadingModeState } from '../types'

/**
 * Suggestion surface behavior for the reading-mode launcher (#6454).
 *
 * The suggestion is a polite status region that opens the quiz or dismisses
 * itself through the shared reading-mode service. These tests pin that
 * behavior and the quiet secondary treatment of the dismissal control, not any
 * decoration string.
 */
const DISMISS = 'POST /api/v2/reading-mode/suggestion-dismissals'

const suggested: ReadingModeState = {
  bandwidth: null,
  intent: null,
  source: null,
  suggested: true,
}

const dismissed: ReadingModeState = { ...suggested, suggested: false }

let ReadingModeLauncher: ComponentType
let ledger: NetworkLedger
let modeState: ReadingModeState | null = suggested
let holdDismiss = false
let releaseDismiss: () => void = () => {}

function dismissCalls() {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === DISMISS)
}

beforeEach(async () => {
  modeState = suggested
  holdDismiss = false
  releaseDismiss = () => {}
  // The launcher is gated by its real env flag; reload so FEATURES reads it,
  // and install the ledger on the api client instance the launcher uses.
  vi.stubEnv('VITE_FEATURE_READING_MODE_QUIZ', 'true')
  vi.resetModules()
  const { default: api } = await import('../services/api')
  ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/reading-mode': () => ({ data: modeState }),
      [DISMISS]: () => ({ data: dismissed }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (!holdDismiss || config.url !== '/v2/reading-mode/suggestion-dismissals') return ledgerAdapter(config)
    return new Promise<AxiosResponse>(resolve => {
      releaseDismiss = () => resolve(ledgerAdapter(config))
    })
  }
  ReadingModeLauncher = (await import('../components/ReadingModeLauncher')).default
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  vi.unstubAllEnvs()
  vi.resetModules()
})

describe('ReadingModeLauncher suggestion surface (#6454)', () => {
  it('announces the suggestion politely and opens the quiz from it', async () => {
    const user = userEvent.setup()
    render(<ReadingModeLauncher />)

    const suggestion = await screen.findByTestId('reading-mode-suggestion')
    expect(suggestion).toHaveAttribute('role', 'status')
    expect(suggestion).toHaveTextContent('Not sure what to read?')

    await user.click(screen.getByTestId('reading-mode-suggestion-take'))
    expect(await screen.findByTestId('reading-mode-quiz')).toBeInTheDocument()
  })

  it('dismisses the suggestion through the shared service', async () => {
    const user = userEvent.setup()
    render(<ReadingModeLauncher />)

    await user.click(await screen.findByTestId('reading-mode-suggestion-dismiss'))

    await waitFor(() => expect(dismissCalls()).toHaveLength(1))
    await waitFor(() =>
      expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument(),
    )
    // The launcher entry stays reachable after a dismissal.
    expect(screen.getByTestId('open-reading-mode-quiz')).toBeInTheDocument()
  })

  it('keeps the dismissal control disabled while its request is in flight', async () => {
    holdDismiss = true
    const user = userEvent.setup()
    render(<ReadingModeLauncher />)

    const dismiss = await screen.findByTestId('reading-mode-suggestion-dismiss')
    await user.click(dismiss)
    expect(dismiss).toBeDisabled()
    expect(screen.getByTestId('reading-mode-suggestion')).toBeInTheDocument()

    releaseDismiss()
    await waitFor(() =>
      expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument(),
    )
  })

  it('renders no suggestion until the server flags one', async () => {
    modeState = null
    render(<ReadingModeLauncher />)

    expect(await screen.findByTestId('open-reading-mode-quiz')).toBeInTheDocument()
    expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument()
  })
})