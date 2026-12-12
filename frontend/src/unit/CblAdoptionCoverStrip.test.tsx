import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { CblAdoptionCoverStrip } from '../components/CblAdoptionCoverStrip'
import api from '../services/api'
import type { CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'
import type { IssueCard } from '../services/issueCardsApi'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const CARDS = 'POST /api/v2/issues/cards'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let cards: IssueCard[]
let requestedIds: number[][]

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

/** Card batches the strip asked for, as the `issue_ids` of each request body. */
const cardRequests = () => ledger.requests().filter(request => `${request.method} ${request.path}` === CARDS)

beforeEach(() => {
  cards = []
  requestedIds = []
  ledger = installNetworkLedger(api, {
    handlers: { [CARDS]: () => ({ data: { items: cards } }) },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.data) {
      const body: { issue_ids?: number[] } = JSON.parse(String(config.data))
      if (body.issue_ids) requestedIds.push(body.issue_ids)
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

it('uses one bounded batch for real canonical covers and omits unresolved rows', async () => {
  cards = [card(11, 'https://comicvine.gamespot.com/issue-11.jpg'), card(12, null)]
  mount([entry(11, 1), entry(12, 2), entry(null, 3)])

  await waitFor(() => expect(cardRequests()).toHaveLength(1))
  expect(requestedIds).toEqual([[11, 12]])
  expect(ledger.unhandled().filter(key => key !== 'GET /api/v2/auth/csrf')).toEqual([])
  expect(await screen.findByAltText('Cover for Series 11 #11')).toHaveAttribute(
    'src',
    'https://comicvine.gamespot.com/issue-11.jpg',
  )
  expect(screen.getByTestId('reading-list-cover-strip')).toBeVisible()
  expect(screen.queryByAltText('Cover for Series 12 #12')).not.toBeInTheDocument()
})

it('renders no decorative placeholder when no matched issue has real cover art', async () => {
  cards = [card(11, null)]
  mount([entry(11, 1)])
  await waitFor(() => expect(cardRequests()).toHaveLength(1))
  expect(requestedIds).toEqual([[11]])
  expect(screen.queryByTestId('cbl-adoption-cover-strip')).not.toBeInTheDocument()
})
