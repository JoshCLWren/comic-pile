import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CblAdoptionCoverStrip } from '../components/CblAdoptionCoverStrip'
import type { CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'
import type { IssueCard } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let cardsResponder: (issueIds: number[]) => LedgerResponse

function cardCalls() {
  return transport.calls('POST /api/v2/issues/cards')
}

function entry(issueId: number | null, position: number): CBLAdoptionPreviewEntry {
  return {
    cbl_position: position,
    cbl_entry_id: position,
    series_name: `Series ${position}`,
    issue_number: String(position),
    series_group_id: `group-${position}`,
    adoption_class: issueId === null ? 'ambiguous_unresolved' : 'existing',
    adoption_decision: issueId === null ? 'unresolved' : 'included_existing',
    adopted: true,
    comicvine_issue_id: issueId === null ? null : `4000-${issueId}`,
    comicvine_series_id: '4050-1',
    series_provider: 'comicvine',
    series_external_id: '4050-1',
    resolved_issue_id: issueId,
    canonical_issue_id: issueId,
    read_status: 'unread',
    read_at: null,
    resolution_status: issueId === null ? 'unresolved' : 'resolved',
    is_duplicate_identity: false,
    collection_excluded: false,
    collection_exclusion_ids: [],
  }
}

function card(issueId: number, cover: string | null, status = 'unread'): IssueCard {
  return {
    issue_id: issueId,
    thread_id: issueId,
    thread_title: `Series ${issueId}`,
    issue_number: String(issueId),
    status,
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: cover,
  }
}

function mount(entries: CBLAdoptionPreviewEntry[]) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  render(
    <QueryClientProvider client={client}>
      <CblAdoptionCoverStrip entries={entries} />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  cardsResponder = () => ({ data: { items: [] } })
  const handlers: HandlerMap = {
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return cardsResponder(body.issue_ids)
    },
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('CblAdoptionCoverStrip accessibility and progressive covers', () => {
  it('shows real cover art with read and unread status and no placeholder art', async () => {
    cardsResponder = () => ({
      data: {
        items: [
          card(11, 'https://comicvine.gamespot.com/issue-11.jpg', 'read'),
          card(12, 'https://comicvine.gamespot.com/issue-12.jpg', 'unread'),
          card(13, null, 'unread'),
        ],
      },
    })
    mount([entry(11, 1), entry(12, 2), entry(13, 3), entry(null, 4)])

    const strip = await screen.findByTestId('cbl-adoption-cover-strip')
    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: [11, 12, 13] })

    const list = within(strip).getByRole('list', { name: 'Covers from matched source issues' })
    const readCover = within(list).getByAltText('Cover for Series 11 #11')
    expect(readCover).toHaveAttribute('src', 'https://comicvine.gamespot.com/issue-11.jpg')
    expect(readCover.closest('li')).toHaveTextContent('Read')

    const unreadCover = within(list).getByAltText('Cover for Series 12 #12')
    expect(unreadCover).toHaveAttribute('src', 'https://comicvine.gamespot.com/issue-12.jpg')
    expect(unreadCover.closest('li')).toHaveTextContent('Unread')
    expect(unreadCover.closest('li')).not.toHaveTextContent('Read')

    expect(within(list).queryByAltText('Cover for Series 13 #13')).not.toBeInTheDocument()
    expect(within(list).queryByAltText('Cover for Series 4 #4')).not.toBeInTheDocument()
    expect(within(list).getAllByRole('img')).toHaveLength(2)
  })

  it('reveals more real covers in pages while preserving source order', async () => {
    const user = userEvent.setup()
    cardsResponder = (issueIds) => ({
      data: {
        items: issueIds.map((issueId) =>
          card(issueId, `https://comicvine.gamespot.com/issue-${issueId}.jpg`, issueId % 2 === 0 ? 'read' : 'unread'),
        ),
      },
    })
    const orderedIds = [18, 17, 16, 15, 14, 13, 12, 11]
    mount(orderedIds.map((issueId, index) => entry(issueId, index + 1)))

    const strip = await screen.findByTestId('cbl-adoption-cover-strip')
    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({
      issue_ids: [13, 14, 15, 16, 17, 18],
    })
    expect(within(strip).getAllByRole('img').map((img) => img.getAttribute('alt'))).toEqual([
      'Cover for Series 18 #18',
      'Cover for Series 17 #17',
      'Cover for Series 16 #16',
      'Cover for Series 15 #15',
      'Cover for Series 14 #14',
      'Cover for Series 13 #13',
    ])

    const more = within(strip).getByRole('button', {
      name: 'Show more covers (6 covers shown, 8 matched issues)',
    })
    await user.click(more)

    await waitFor(() => expect(cardCalls()).toHaveLength(2))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[1]!)).toEqual({
      issue_ids: [11, 12, 13, 14, 15, 16, 17, 18],
    })
    expect(await within(strip).findByAltText('Cover for Series 11 #11')).toBeInTheDocument()
    expect(within(strip).getAllByRole('img')).toHaveLength(8)
    expect(within(strip).getAllByRole('img').at(-1)).toHaveAttribute('alt', 'Cover for Series 11 #11')
    expect(within(strip).queryByRole('button', { name: /Show more covers/ })).not.toBeInTheDocument()
  })

  it('keeps the pager reachable when the first page has no renderable covers and reveals a later safe cover', async () => {
    const user = userEvent.setup()
    cardsResponder = (issueIds) => ({
      data: {
        items: issueIds.map((issueId) =>
          card(
            issueId,
            issueId === 11
              ? 'https://comicvine.gamespot.com/issue-11.jpg'
              : issueId % 2 === 0
                ? null
                : 'javascript:alert(1)',
            'read',
          ),
        ),
      },
    })
    const orderedIds = [17, 16, 15, 14, 13, 12, 11]
    mount(orderedIds.map((issueId, index) => entry(issueId, index + 1)))

    const strip = await screen.findByTestId('cbl-adoption-cover-strip')
    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({
      issue_ids: [12, 13, 14, 15, 16, 17],
    })
    expect(within(strip).queryByRole('img')).not.toBeInTheDocument()

    const more = within(strip).getByRole('button', {
      name: 'Show more covers (0 covers shown, 7 matched issues)',
    })
    await user.click(more)

    await waitFor(() => expect(cardCalls()).toHaveLength(2))
    expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[1]!)).toEqual({
      issue_ids: [11, 12, 13, 14, 15, 16, 17],
    })
    const cover = await within(strip).findByAltText('Cover for Series 11 #11')
    expect(cover).toHaveAttribute('src', 'https://comicvine.gamespot.com/issue-11.jpg')
    expect(cover.closest('li')).toHaveTextContent('Read')
    expect(within(strip).getAllByRole('img')).toHaveLength(1)
    expect(within(strip).queryByRole('button', { name: /Show more covers/ })).not.toBeInTheDocument()
  })

  it('does not render an unsafe cover URL as placeholder art', async () => {
    cardsResponder = () => ({
      data: { items: [card(11, 'javascript:alert(1)', 'unread')] },
    })
    mount([entry(11, 1)])

    await waitFor(() => expect(cardCalls()).toHaveLength(1))
    expect(screen.queryByTestId('cbl-adoption-cover-strip')).not.toBeInTheDocument()
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
  })
})
