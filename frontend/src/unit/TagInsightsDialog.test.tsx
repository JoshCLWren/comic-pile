/**
 * The tag metadata view (#7753).
 *
 * Clicking a tag on Roll must answer what the tag covers: how many comics
 * carry it, which ones, the saved-rating spread, and where the direct
 * assignments live. These cases pin the rendered summary and the bounded
 * paging contract against the real service layer.
 */
import { cleanup, render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { TagInsightsDialog } from '../components/Tags/TagInsightsDialog'
import { clearAccessToken, setAccessToken } from '../services/api'
import type { Tag, TagInsights, TagInsightsComic } from '../services/api-tags'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import {
  installReadingListTransport,
  type ReadingListTransport,
} from './testUtils/readingListTransport'

const tag: Tag = {
  id: 7,
  name: 'character:Ben Urich',
  normalized_name: 'character:ben urich',
  scope: 'private',
  owner_user_id: 1,
  color: '#DC2626',
  created_at: '',
  updated_at: '',
}

function comic(issueId: number): TagInsightsComic {
  return {
    issue_id: issueId,
    thread_id: 3,
    thread_title: 'Cable',
    issue_number: String(issueId),
    status: issueId % 2 === 0 ? 'read' : 'unread',
    read_at: issueId % 2 === 0 ? '2026-12-01T00:00:00.000Z' : null,
    rating: issueId % 2 === 0 ? 4.5 : null,
    sources: ['Issue', 'Thread'],
  }
}

function insights(offset: number): TagInsights {
  return {
    tag,
    assignments_by_target_type: { Issue: 2, ReadingList: 1, Thread: 1 },
    total_assignments: 4,
    comic_count: 60,
    read_comics: 40,
    unread_comics: 20,
    ratings: {
      rated_comics: 55,
      average: 3.45,
      median: 3.5,
      minimum: 0.5,
      maximum: 5,
    },
    comics: [comic(offset + 1), comic(offset + 2)],
    limit: 50,
    offset,
    has_more: offset === 0,
  }
}

describe('tag insights dialog (#7753)', () => {
  let transport: ReadingListTransport

  beforeEach(() => {
    setAccessToken('test-token')
    const handlers: HandlerMap = {
      'GET /api/v2/tags/7/insights': (request) => ({
        data: insights(Number(request.query.offset?.[0] ?? 0)),
      }),
    }
    transport = installReadingListTransport(handlers)
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    cleanup()
    transport.restore()
    clearAccessToken()
    vi.restoreAllMocks()
    expect(unhandled).toEqual([])
  })

  it('renders the tag summary, rating spread and tagged comics', async () => {
    render(<TagInsightsDialog tag={tag} onClose={() => {}} />)

    expect(await screen.findByText('3.45')).toBeInTheDocument()
    expect(screen.getByText('3.50')).toBeInTheDocument()
    expect(screen.getByText('5.00')).toBeInTheDocument()
    expect(screen.getByText('0.50')).toBeInTheDocument()
    expect(screen.getByText('60')).toBeInTheDocument()
    expect(screen.getByText('40')).toBeInTheDocument()
    expect(screen.getByText('20')).toBeInTheDocument()
    expect(screen.getByText('55')).toBeInTheDocument()
    expect(
      screen.getByText('Direct assignments: 2 issues, 1 reading list, 1 series.'),
    ).toBeInTheDocument()
    expect(screen.getByText('1–2 of 60')).toBeInTheDocument()
    expect(screen.getByText('Cable #1')).toBeInTheDocument()
    expect(screen.getByText('Cable #2')).toBeInTheDocument()
    expect(screen.getByText('Unread · direct · from series')).toBeInTheDocument()
    expect(screen.getByText('4.5 / 5')).toBeInTheDocument()
    expect(screen.getByText('Not rated')).toBeInTheDocument()
  })

  it('pages the comic list through the bounded offset', async () => {
    const user = userEvent.setup()
    render(<TagInsightsDialog tag={tag} onClose={() => {}} />)

    expect(await screen.findByText('1–2 of 60')).toBeInTheDocument()
    expect(screen.queryByText('51–52 of 60')).toBeNull()

    await user.click(screen.getByRole('button', { name: 'Next' }))

    expect(await screen.findByText('51–52 of 60')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled()
    const pages = transport.calls('GET /api/v2/tags/7/insights')
    expect(pages.map((page) => page.query.offset)).toEqual([['0'], ['50']])
    expect(pages.map((page) => page.query.limit)).toEqual([['50'], ['50']])

    await user.click(screen.getByRole('button', { name: 'Previous' }))

    expect(await screen.findByText('1–2 of 60')).toBeInTheDocument()
  })
})
