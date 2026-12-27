import { fireEvent, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { renderAppAtRoute } from '../test/network-budget/appNetworkHarness'

afterEach(() => vi.unstubAllGlobals())

it.each(['empty', 'failed', 'filled'])('keeps More usable with %s ambient data', async state => {
  vi.stubGlobal('ResizeObserver', class {
    constructor(private callback: (entries: { contentRect: { width: number; height: number } }[]) => void) {}
    observe() { this.callback([{ contentRect: { width: 390, height: 844 } }]) }
    disconnect() {}
    unobserve() {}
  })
  const app = renderAppAtRoute('/more', {
    handlers: {
      'GET /api/v2/creators/showcase': () => ({ data: { scenes: [], fallback: { issues: [] } } }),
      'GET /api/v2/ambientCovers': () => {
        if (state === 'failed') return { status: 500, data: { detail: 'Unavailable' } }
        const items = state === 'filled' ? [{ issue_id: 5, issue_number: '1', image_url: '/art/5.jpg' }] : []
        return { data: { items, next_page_token: null } }
      },
    },
  })
  await app.settle()
  const menu = within(screen.getByRole('main'))
  // One wall belongs to the shared shell, not to an individual page.
  const wall = screen.getByTestId('ambient-cover-canvas')
  expect(wall.closest('main')).toBeNull()
  expect(wall).toHaveAttribute('aria-hidden', 'true')
  expect(wall).toHaveAttribute('data-state', state === 'filled' ? 'ready' : 'empty')
  expect(menu.queryByTestId('creator-showcase-strip')).toBeNull()
  expect(menu.queryByRole('alert')).toBeNull()
  const paths = app.ledger.requests().map(request => request.path)
  expect(paths.filter(path => path.includes('ambientCovers'))).toEqual(['/api/v2/ambientCovers'])
  expect(paths).not.toContain('/api/v2/creators/showcase')
  if (state === 'filled') {
    const pause = menu.getByRole('button', { name: 'Pause background art' })
    fireEvent.click(pause)
    expect(pause).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByTestId('ambient-cover-canvas')).toBe(wall)
  }
  expect(menu.queryByRole('link', { name: /^Public demo/ })).not.toBeInTheDocument()
  await app.perform('open-glossary', () => menu.getByRole('link', { name: /^Glossary & help/ }).click())
  expect(app.currentPath()).toBe('/glossary')
  // A route change reuses the same wall and its cached cover list.
  expect(screen.getByTestId('ambient-cover-canvas')).toBe(wall)
})
