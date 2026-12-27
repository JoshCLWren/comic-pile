import type { ReactNode } from 'react'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, expect, it, vi } from 'vitest'
import { AmbientWallProvider, useAmbientWall, useCreatorWall, useHeldWall, type CreatorWallScene } from '../contexts/AmbientWallContext'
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

/** Stands in for Roll: it hands the shell a creator's covers and can hold the wall. */
function CreatorPage({ scene, held = false }: { scene: CreatorWallScene | null; held?: boolean }) {
  useCreatorWall(scene)
  useHeldWall(held)
  return null
}

function creatorScene(name: string): NonNullable<CreatorWallScene['art']> {
  return {
    key: name,
    covers: Array.from({ length: 6 }, (_, index) => ({ id: index, coverUrl: `/covers/${name}/${index}.jpg` })),
    onCoverError: () => undefined,
  }
}

const paintedSources = () => [...new Set(Array.from(
  screen.getByTestId('ambient-cover-canvas').querySelectorAll('img'),
  image => new URL(image.src).pathname.split('/')[2],
))]

it('shows a creator instead of the pool, and the cached pool again once the creator leaves (#8014)', async () => {
  stubMeasuredViewport()
  const ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/ambientCovers': () => ({
        data: {
          items: Array.from({ length: 24 }, (_, index) => (
            { issue_id: index, issue_number: '1', image_url: `/covers/pool/${index}.jpg` })),
          next_page_token: null,
        },
      }),
    },
  })
  const first = creatorScene('first')
  const second = creatorScene('second')
  const view = (page: ReactNode, ownerId = 1) => (
    <AmbientWallProvider ownerId={ownerId}><PauseControl />{page}</AmbientWallProvider>
  )
  const { rerender } = render(view(<CreatorPage scene={{ art: null, next: null }} />))
  await waitFor(() => expect(paintedSources()).toEqual(['pool']))

  // Decoding art is never the painted wall, and is promoted without a remount.
  rerender(view(<CreatorPage scene={{ art: null, next: { ...first, onReady: () => undefined } }} />))
  expect(paintedSources()).toEqual(['pool'])
  const staged = screen.getByTestId('creator-exhibit-staging')
  rerender(view(<CreatorPage scene={{ art: first, next: { ...second, onReady: () => undefined } }} />))
  expect(screen.getByTestId('ambient-cover-canvas')).toBe(staged)
  expect(paintedSources()).toEqual(['first'])

  // Clearing the creator brings the pool back even into a paused or held wall.
  fireEvent.click(screen.getByRole('button', { name: 'Pause background art' }))
  rerender(view(<CreatorPage held scene={null} />))
  await waitFor(() => expect(paintedSources()).toEqual(['pool']))

  // Leaving the page clears its creator and its hold without being told to.
  rerender(view(<CreatorPage scene={{ art: second, next: null }} />))
  expect(paintedSources()).toEqual(['second'])
  rerender(view(null))
  await waitFor(() => expect(paintedSources()).toEqual(['pool']))
  expect(ledger.requests()).toHaveLength(1)

  // Another account never sees the last one's creator.
  rerender(view(<CreatorPage scene={{ art: second, next: null }} />))
  rerender(view(null, 2))
  expect(screen.queryByTestId('creator-exhibit-staging')).toBeNull()
  await waitFor(() => expect(paintedSources()).toEqual(['pool']))
})
