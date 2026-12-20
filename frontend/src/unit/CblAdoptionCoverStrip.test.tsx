import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { CblAdoptionCoverStrip } from '../components/CblAdoptionCoverStrip'
import type { CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'
import type { IssueCard } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let cardsResponder: (issueIds: number[]) => LedgerResponse

function cardCalls() { return transport.calls('POST /api/v2/issues/cards') }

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

function card(issueId: number, cover: string | null): IssueCard {
  return {
    issue_id: issueId,
    thread_id: issueId,
    thread_title: `Series ${issueId}`,
    issue_number: String(issueId),
    status: 'unread',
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

it('uses one bounded batch for real canonical covers and omits unresolved rows', async () => {
  cardsResponder = () => ({
    data: {
      items: [
        card(11, 'https://comicvine.gamespot.com/issue-11.jpg'),
        card(12, null),
      ],
    },
  })
  mount([entry(11, 1), entry(12, 2), entry(null, 3)])

  await waitFor(() => expect(cardCalls()).toHaveLength(1))
  expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: [11, 12] })
  expect(await screen.findByAltText('Cover for Series 11 #11')).toHaveAttribute(
    'src',
    'https://comicvine.gamespot.com/issue-11.jpg',
  )
  expect(screen.getByTestId('reading-list-cover-strip')).toBeVisible()
  expect(screen.queryByAltText('Cover for Series 12 #12')).not.toBeInTheDocument()
})

it('renders no decorative placeholder when no matched issue has real cover art', async () => {
  cardsResponder = () => ({ data: { items: [card(11, null)] } })
  mount([entry(11, 1)])
  await waitFor(() => expect(cardCalls()).toHaveLength(1))
  expect(jsonBody<{ issue_ids: number[] }>(cardCalls()[0]!)).toEqual({ issue_ids: [11] })
  expect(screen.queryByTestId('cbl-adoption-cover-strip')).not.toBeInTheDocument()
})
