import { render, screen, waitFor } from '../test/renderWithQueryClient'
import type { ComponentType } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const READING_MODE = 'GET /api/v2/reading-mode'

let ledger: NetworkLedger | null = null

/**
 * Load the launcher with the quiz flag set through its real env variable.
 * Modules are reset so FEATURES reads the stubbed value, and the ledger is
 * installed on the api client instance that the freshly loaded launcher uses.
 */
async function loadLauncher(enabled: boolean): Promise<ComponentType> {
  vi.stubEnv('VITE_FEATURE_READING_MODE_QUIZ', enabled ? 'true' : 'false')
  vi.resetModules()
  const { default: api } = await import('../services/api')
  ledger = installNetworkLedger(api, {
    handlers: { [READING_MODE]: () => ({ data: null }) },
  })
  const mod = await import('../components/ReadingModeLauncher')
  return mod.default
}

describe('ReadingModeLauncher production gating (issue #1945)', () => {
  afterEach(() => {
    expect(ledger?.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    ledger = null
    vi.unstubAllEnvs()
    vi.restoreAllMocks()
    vi.resetModules()
  })

  it('renders nothing on the normal production Roll surface when the quiz feature is disabled', async () => {
    const Launcher = await loadLauncher(false)

    const { container } = render(<Launcher />)

    expect(screen.queryByTestId('open-reading-mode-quiz')).not.toBeInTheDocument()
    expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument()
    expect(screen.queryByText('Find my reading mode')).not.toBeInTheDocument()
    expect(container).toBeEmptyDOMElement()
  })

  it('exposes the launcher and quiz entry point only when the feature is explicitly enabled', async () => {
    const Launcher = await loadLauncher(true)

    render(<Launcher />)

    expect(screen.getByTestId('open-reading-mode-quiz')).toHaveTextContent(
      'Find my reading mode',
    )
    await waitFor(() => expect(ledger?.requests().map(request => `${request.method} ${request.path}`)).toContain(READING_MODE))
  })
})
