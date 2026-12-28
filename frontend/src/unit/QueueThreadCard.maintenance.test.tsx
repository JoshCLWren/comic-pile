import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport
let refreshResponses: LedgerResponse[]

beforeEach(() => {
  refreshResponses = []
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 42, thread_id: 1, issue_number: '4', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
    'POST /api/v2/comicvine/issues/42/metadata:refresh': () =>
      (refreshResponses.length > 0
        ? refreshResponses.shift()!
        : {
            data: {
              issue_id: 42,
              refreshed: true,
              comicvine_issue_id: '12345',
              outcome: 'complete',
              retry_after_seconds: null,
            },
          }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  for (const issueId of [41, 42]) {
    handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = () => ({
      data: {
        issue_id: issueId,
        thread_id: 1,
        thread_title: 'Stormwatch Vol. 1',
        has_confirmed_identity: issueId === 42,
        comicvine_issue_id: issueId === 42 ? '12345' : null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    })
    handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({ data: null })
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('QueueThreadCard maintenance rows', () => {
  it('shows the truthful maintenance count and direct rows without opening Thread', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    const thread = createMockThread({
      title: 'Stormwatch Vol. 1',
      maintenance: {
        unmapped_issue_count: 1,
        mapped_missing_cover_count: 1,
        missing_cover_issue_count: 2,
        affected_issue_count: 2,
        affected_issues: [
          {
            issue_id: 41,
            issue_number: '3',
            status: 'read',
            has_confirmed_identity: false,
            cover_image_url: null,
          },
          {
            issue_id: 42,
            issue_number: '4',
            status: 'unread',
            has_confirmed_identity: true,
            cover_image_url: null,
          },
        ],
        affected_issue_limit_reached: false,
      },
    })
    renderCard(thread, { onCardClick })

    const toggle = screen.getByRole('button', { name: 'Show 2 matching comics' })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await user.click(toggle)

    expect(onCardClick).not.toHaveBeenCalled()
    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent(
      '2 matching issues',
    )
    expect(screen.getByText('Matched to ComicVine, but no usable cover is stored')).toBeInTheDocument()
    expect(screen.getByText('Not matched to ComicVine yet')).toBeInTheDocument()
    expect(within(screen.getByTestId('queue-maintenance-issues')).getByRole('button', { name: 'Match issue #3 to ComicVine' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })

  it('stops offering a retry once the provider confirms it has no usable cover', async () => {
    const user = userEvent.setup()
    refreshResponses.push({
      data: {
        issue_id: 42,
        refreshed: true,
        comicvine_issue_id: '12345',
        outcome: 'complete',
        retry_after_seconds: null,
      },
    })
    const thread = createMockThread({
      title: 'Stormwatch Vol. 1',
      maintenance: {
        unmapped_issue_count: 0,
        mapped_missing_cover_count: 1,
        missing_cover_issue_count: 1,
        affected_issue_count: 1,
        affected_issues: [
          {
            issue_id: 42,
            issue_number: '4',
            status: 'unread',
            has_confirmed_identity: true,
            cover_image_url: null,
          },
        ],
        affected_issue_limit_reached: false,
      },
    })
    renderCard(thread, { onCardClick: vi.fn() })

    await user.click(screen.getByRole('button', { name: 'Show 1 matching comic' }))
    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Retry cover' })).not.toBeInTheDocument(),
    )
    expect(screen.getByText(/provider has no usable cover/)).toBeInTheDocument()
  })

  it('shows the upcoming date separately from missing mapping', () => {
    const thread = createMockThread({
      title: 'Absolute Batman: Beyond Ark M',
      upcoming: {
        issue_count: 1,
        next_on_sale_date: '2026-12-16',
        issues: [{ issue_id: 7, issue_number: '1', on_sale_date: '2026-12-16' }],
        issue_limit_reached: false,
      },
    })
    renderCard(thread)

    expect(screen.getByTestId('queue-upcoming-summary')).toBeInTheDocument()
    expect(screen.getByText('next Dec 16')).toBeVisible()
    expect(screen.getByText('1 upcoming issue')).toBeVisible()
    // Mapping absence keeps its own independent indicator.
    expect(screen.getByTestId('series-unmapped')).toBeVisible()
  })
})
