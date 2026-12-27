import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { browsePage, renderPage, serveBrowseResponder, source } from './CblBrowserPage.fixture'

const first = 'first-boundary'
const second = 'second-boundary'
const url = (token: string) => `/cbl-sources?page=2&token=${token}`
const locationParams = () => new URLSearchParams(screen.getByTestId('location-search').textContent ?? '')

function serveCursorPages() {
  const pages = new Map([[first, source], [second, { ...source, id: 8, name: 'Second Universe' }]])
  const requests: string[] = []
  serveBrowseResponder((_call, request) => {
    const token = request.query.page_token?.[0] ?? ''
    requests.push(token)
    const item = pages.get(token)
    return { data: browsePage({ items: item ? [item] : [], page: 2, total: 51, total_pages: 2, has_previous: true }) }
  })
  return requests
}

describe('CBL source browse cursor identity (#7605)', () => {
  it('fetches distinct rows for two cursors with the same page number in one query client', async () => {
    const user = userEvent.setup()
    const requests = serveCursorPages()
    renderPage([url(second), url(first)])
    expect(await screen.findByRole('button', { name: /Ultimate Universe/ })).toBeVisible()
    await user.click(screen.getByRole('button', { name: 'history-back' }))
    expect(await screen.findByRole('button', { name: /Second Universe/ })).toBeVisible()
    expect(screen.queryByRole('button', { name: /Ultimate Universe/ })).not.toBeInTheDocument()
    expect(requests).toEqual([first, second])
  })

  it('preserves the opaque cursor on the source preview and its Back to results link', async () => {
    const user = userEvent.setup()
    const requests = serveCursorPages()
    renderPage(url(second))
    await user.click(await screen.findByRole('button', { name: /Second Universe/ }))
    expect(locationParams().get('list')).toBe('8')
    expect(locationParams().get('token')).toBe(second)
    const back = await screen.findByRole('link', { name: 'Back to results' })
    expect(back).toHaveAttribute('href', url(second))
    await user.click(back)
    expect(await screen.findByRole('button', { name: /Second Universe/ })).toBeVisible()
    expect(locationParams().has('list')).toBe(false)
    expect(locationParams().get('token')).toBe(second)
    expect(requests).toEqual([second])
  })
})
