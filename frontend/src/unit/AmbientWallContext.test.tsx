import type { ReactNode } from 'react'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, expect, it, vi } from 'vitest'
import { AmbientWallProvider, useAmbientWall } from '../contexts/AmbientWallContext'
import api from '../services/api'
import { installNetworkLedger } from '../test/network-budget/requestLedger'

const original = api.defaults.adapter
afterEach(() => {
  api.defaults.adapter = original
  vi.unstubAllGlobals()
})

function PauseControl() {
  const { available, paused, togglePaused } = useAmbientWall()
  return available ? (
    <button type="button" aria-pressed={paused} onClick={togglePaused}>
      Pause background art
    </button>
  ) : null
}

function stubMeasuredViewport() {
  vi.stubGlobal('ResizeObserver', class {
    constructor(private callback: (entries: { contentRect: { width: number; height: number } }[]) => void) {}
    observe() { this.callback([{ contentRect: { width: 390, height: 844 } }]) }
    disconnect() {}
    unobserve() {}
  })
}

it('owns one wall, reads the cover pool once and shares its pause across the app', async () => {
  stubMeasuredViewport()
  const ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/ambientCovers': () => ({
        data: {
          items: [{ issue_id: 1, issue_number: '1', image_url: '/covers/1.jpg' }],
          next_page_token: null,
        },
      }),
    },
  })

  const view = (children: ReactNode) => (
    <AmbientWallProvider ownerId={1}>{children}</AmbientWallProvider>
  )
  const { rerender } = render(view(<><PauseControl /><p>first route</p></>))

  await waitFor(() =>
    expect(screen.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready'),
  )
  expect(ledger.requests()).toHaveLength(1)
  const wall = screen.getByTestId('app-cover-wall')
  const pause = screen.getByRole('button', { name: 'Pause background art' })
  fireEvent.click(pause)
  expect(pause).toHaveAttribute('aria-pressed', 'true')
  expect(screen.getByTestId('ambient-cover-canvas')).toBeInTheDocument()

  // A route swap replaces the page, never the wall or its cover read.
  rerender(view(<p>second route</p>))
  expect(screen.getByTestId('app-cover-wall')).toBe(wall)
  expect(ledger.requests()).toHaveLength(1)
})

it('treats a malformed cover-pool response as no covers instead of crashing the app', async () => {
  stubMeasuredViewport()
  installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/ambientCovers': () => ({ data: {} }),
    },
  })

  render(
    <AmbientWallProvider ownerId={1}>
      <p>page content</p>
    </AmbientWallProvider>,
  )

  await waitFor(() => expect(screen.getByTestId('app-cover-wall')).toBeInTheDocument())
  expect(screen.getByText('page content')).toBeInTheDocument()
  expect(screen.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
})

it('renders no wall for a guest', () => {
  render(<AmbientWallProvider ownerId={0}><PauseControl /></AmbientWallProvider>)
  expect(screen.queryByTestId('app-cover-wall')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Pause background art' })).toBeNull()
})
