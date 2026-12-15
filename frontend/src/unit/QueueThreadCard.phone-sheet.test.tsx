import { fireEvent, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let cardTitle = 'Alpha Flight'

function stubViewport(band: 'mobile' | 'desktop') {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: band === 'mobile' ? query.includes('max-width: 767px') : query.includes('min-width: 1024px'),
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  }))
}

beforeEach(() => {
  cardTitle = 'Alpha Flight'
  stubViewport('mobile')
  const handlers: HandlerMap = {}
  for (const id of [1, 7]) {
    handlers[`GET /api/v2/threads/${id}/issues`] = () => ({
      data: {
        issues: [{ id: 70, thread_id: id, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    })
    handlers[`GET /api/v2/issues/70/comicvine`] = () => ({ data: null })
    handlers[`GET /api/v2/comicvine/issues/70/identity`] = () => ({
      data: {
        issue_id: 70,
        thread_id: id,
        thread_title: cardTitle,
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    })
    handlers[`GET /api/v2/tags/effective/issues/70`] = () => ({
      data: { target_type: 'Issue', target_id: 70, direct_tags: [], effective_tags: [] },
    })
  }
  transport = installReadingListTransport({
    ...handlers,
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: {
          items: body.issue_ids.map((issueId) => ({
            issue_id: issueId,
            thread_id: 7,
            thread_title: cardTitle,
            issue_number: '1',
            status: 'unread',
            rating: null,
            mapping_state: 'unmapped',
            has_confirmed_identity: false,
            cover_image_url: null,
          })),
        },
      }
    },
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('QueueThreadCard phone issue sheet (#6643)', () => {
  beforeEach(() => {
    vi.spyOn(window.history, 'pushState')
    vi.spyOn(window.history, 'back').mockImplementation(() => {})
  })

  it('opens the shared exact-issue detail in a sheet on phones, not inline', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread({ id: 7, title: 'Alpha Flight' }))

    await user.click(screen.getByRole('button', { name: 'Read & Rate' }))

    const sheet = screen.getByTestId('queue-issue-sheet')
    expect(sheet).toBeInTheDocument()
    expect((await within(sheet).findAllByText('Alpha Flight')).length).toBeGreaterThan(0)
    expect(screen.queryByRole('region', { name: /Exact issue actions/ })).not.toBeInTheDocument()
    expect(window.history.pushState).toHaveBeenCalledTimes(1)
  })

  it('closes with the Close control, popping its history entry and restoring the row control', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread())
    const opener = screen.getByRole('button', { name: 'Read & Rate' })
    await user.click(opener)

    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(window.history.back).toHaveBeenCalledTimes(1)
    expect(opener).toHaveFocus()
  })

  it('closes on browser Back without leaving the Queue surface', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread())
    await user.click(screen.getByRole('button', { name: 'Read & Rate' }))
    expect(screen.getByTestId('queue-issue-sheet')).toBeInTheDocument()

    // Browser Back pops the pushed same-URL entry: the URL is unchanged and
    // the marker disappears from history state before popstate fires.
    window.history.replaceState({}, '')
    fireEvent.popState(window)

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(window.history.back).not.toHaveBeenCalled()
  })

  it('opens the same exact-issue detail as a right-side drawer on desktop', async () => {
    cardTitle = 'Test Thread'
    stubViewport('desktop')
    const user = userEvent.setup()
    renderCard(createMockThread())
    const opener = screen.getByRole('button', { name: 'Read & Rate' })

    await user.click(opener)

    const drawer = screen.getByTestId('queue-issue-sheet')
    expect(drawer).toHaveAttribute('role', 'dialog')
    expect((await within(drawer).findAllByText('Test Thread')).length).toBeGreaterThan(0)
    expect(screen.queryByRole('region', { name: /Exact issue actions/ })).not.toBeInTheDocument()
    expect(window.history.pushState).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(opener).toHaveFocus()
  })
})
