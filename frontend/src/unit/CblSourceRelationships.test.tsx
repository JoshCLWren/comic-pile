import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { CblSourceDetailPanel } from '../components/CblSourceDetailPanel'
import { CblSourceRelationships } from '../components/CblSourceRelationships'
import api from '../services/api'
import type {
  CBLAdoptionPreview,
  CBLSourceListDetail,
  CBLSourceReadingListRelationship,
  CBLSourceReadingListRelationshipsResponse,
} from '../services/api-cbl-sources'
import { installNetworkLedger, type HandlerMap, type NetworkLedger } from '../test/network-budget/requestLedger'

const RELATIONSHIPS = 'GET /api/v2/cblSources/500/readingListRelationships'
const originalAdapter = api.defaults.adapter
let handlers: HandlerMap
let ledger: NetworkLedger

function relationship(
  overrides: Partial<CBLSourceReadingListRelationship>,
): CBLSourceReadingListRelationship {
  return {
    definition_id: 700,
    reading_list_id: 100,
    reading_list_name: 'Ultimate Universe',
    relationship: 'exact',
    occurrence_status: 'exact',
    list_occurrence_count: 130,
    source_occurrence_count: 130,
    ordered_common_occurrence_count: 130,
    list_only_occurrence_count: 0,
    source_only_occurrence_count: 0,
    repeated_list_occurrence_count: 0,
    repeated_source_occurrence_count: 0,
    list_unresolved_occurrence_count: 0,
    source_unresolved_occurrence_count: 0,
    explicitly_linked: false,
    source_link_status: 'unlinked',
    ...overrides,
  }
}

function responseFor(
  relationships: CBLSourceReadingListRelationship[],
): CBLSourceReadingListRelationshipsResponse {
  return {
    source_id: 500,
    source_revision_sha: 'rev-source',
    source_occurrence_count: 130,
    relationships,
  }
}

function renderRelationships(sourceId = 500) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CblSourceRelationships sourceId={sourceId} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  handlers = {}
  ledger = installNetworkLedger(api, { handlers })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
  expect(ledger.unhandled()).toEqual([])
})

describe('CblSourceRelationships (#6946)', () => {
  it('surfaces inside the source detail panel for the opened source', async () => {
    const detail: CBLSourceListDetail = {
      id: 7,
      name: 'Ultimate Reading Order',
      source_path: 'Marvel/Ultimate.cbl',
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
      declared_issue_count: 1,
      content_hash: 'hash-1',
      revision_sha: 'rev-1',
      entries_total: 1,
      entries_offset: 0,
      entries_limit: 200,
      entries: [
        {
          position: 1,
          series_name: 'Ultimate Spider-Man',
          issue_number: '1',
          volume_year: 2000,
          publication_year: 2000,
          comicvine_issue_id: '400001',
          comicvine_volume_id: null,
        },
      ],
    }
    const preview: CBLAdoptionPreview = {
      source: {
        source_list_id: 7,
        source_repository: 'JoshCLWren/CBL-ReadingLists',
        source_path: 'Marvel/Ultimate.cbl',
        content_hash: 'hash-1',
        revision_sha: 'rev-1',
      },
      total_positions: 1,
      entries: [],
      summary: {
        reused_existing_count: 0,
        missing_would_create_count: 0,
        excluded_count: 0,
        unresolved_count: 0,
        awaiting_opt_in_count: 0,
        final_adopted_count: 0,
        final_adopted_order: [],
        reused_existing_positions: [],
        missing_would_create_positions: [],
        excluded_positions: [],
        unresolved_positions: [],
        awaiting_opt_in_positions: [],
      },
    }
    handlers['GET /api/v2/cblSources/7'] = () => ({ data: detail })
    handlers['GET /api/v2/cblSources/7/adoptionPreview'] = () => ({ data: preview })
    handlers['GET /api/v2/cblSources/7/readingListRelationships'] = () => ({
      data: {
        source_id: 7,
        source_revision_sha: 'rev-1',
        source_occurrence_count: 1,
        relationships: [relationship({ reading_list_id: 55, reading_list_name: 'My Ultimate Order' })],
      },
    })
    handlers['POST /api/v2/issues/cards'] = () => ({ data: { items: [] } })

    const client = new QueryClient({
      defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
    })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/cbl-sources?list=7']}>
          <CblSourceDetailPanel listId={7} />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const section = await screen.findByTestId('cbl-source-relationships')
    expect(await within(section).findByRole('link', { name: 'My Ultimate Order' })).toHaveAttribute(
      'href',
      '/reading-lists/55',
    )
    expect(section).toHaveTextContent('Exact match')
  })


  it('shows an exact unlinked participation linked by its stable list ID', async () => {
    handlers[RELATIONSHIPS] = () => ({ data: responseFor([relationship({})]) })

    renderRelationships()

    const row = await screen.findByTestId('cbl-source-relationship-100')
    expect(ledger.requests()).toMatchObject([{ method: 'GET', path: RELATIONSHIPS.slice(4) }])
    expect(within(row).getByRole('link', { name: 'Ultimate Universe' })).toHaveAttribute(
      'href',
      '/reading-lists/100',
    )
    expect(row).toHaveTextContent('Exact match')
    expect(row).toHaveTextContent('130 shared in order')
    // An exact content match is reported without inventing a stored link.
    expect(row).not.toHaveTextContent('Linked to')
  })

  it('shows adaptation evidence and the earlier-revision link status', async () => {
    handlers[RELATIONSHIPS] = () => ({
      data: responseFor([
        relationship({
          reading_list_id: 101,
          reading_list_name: 'Absolute Universe',
          relationship: 'adaptation',
          occurrence_status: 'partial',
          list_occurrence_count: 105,
          source_occurrence_count: 100,
          ordered_common_occurrence_count: 76,
          list_only_occurrence_count: 29,
          source_only_occurrence_count: 24,
          explicitly_linked: true,
          source_link_status: 'linked_current_revision',
        }),
        relationship({
          definition_id: 720,
          reading_list_id: 104,
          reading_list_name: 'Changed Order',
          relationship: 'unrelated',
          occurrence_status: 'disjoint',
          list_occurrence_count: 3,
          source_occurrence_count: 4,
          ordered_common_occurrence_count: 0,
          list_only_occurrence_count: 3,
          source_only_occurrence_count: 4,
          explicitly_linked: true,
          source_link_status: 'linked_revision_changed',
        }),
      ]),
    })

    renderRelationships()

    const adaptation = await screen.findByTestId('cbl-source-relationship-101')
    expect(adaptation).toHaveTextContent('Adaptation · partial overlap')
    expect(adaptation).toHaveTextContent('76 shared in order')
    expect(adaptation).toHaveTextContent('29 list-only')
    expect(adaptation).toHaveTextContent('24 source-only')
    expect(adaptation).toHaveTextContent('Linked to this source')

    const unrelated = screen.getByTestId('cbl-source-relationship-104')
    expect(within(unrelated).getByRole('link', { name: 'Changed Order' })).toHaveAttribute(
      'href',
      '/reading-lists/104',
    )
    expect(unrelated).toHaveTextContent('No shared issues')
    expect(unrelated).toHaveTextContent('Linked to an earlier revision')
  })

  it('distinguishes a reordered adaptation from a partial one', async () => {
    handlers[RELATIONSHIPS] = () => ({
      data: responseFor([
        relationship({
          reading_list_id: 109,
          reading_list_name: 'Same Issues New Order',
          relationship: 'adaptation',
          occurrence_status: 'reordered',
          list_occurrence_count: 6,
          source_occurrence_count: 6,
          ordered_common_occurrence_count: 4,
          list_only_occurrence_count: 2,
          source_only_occurrence_count: 2,
        }),
      ]),
    })

    renderRelationships()

    const reordered = await screen.findByTestId('cbl-source-relationship-109')
    expect(reordered).toHaveTextContent('Adaptation · same issues, different order')
    expect(reordered).toHaveTextContent('4 shared, order differs')
    expect(reordered).toHaveTextContent('2 list-only')
    expect(reordered).toHaveTextContent('2 source-only')
  })

  it('never presents repeated or unresolved participations as exact', async () => {
    handlers[RELATIONSHIPS] = () => ({
      data: responseFor([
        relationship({
          reading_list_id: 107,
          reading_list_name: 'Repeated',
          relationship: 'adaptation',
          occurrence_status: 'partial',
          list_occurrence_count: 7,
          source_occurrence_count: 6,
          ordered_common_occurrence_count: 6,
          list_only_occurrence_count: 1,
          repeated_list_occurrence_count: 1,
        }),
        relationship({
          reading_list_id: 108,
          reading_list_name: 'Unresolved',
          relationship: 'incomplete',
          occurrence_status: 'incomplete',
          list_occurrence_count: 6,
          source_occurrence_count: 6,
          ordered_common_occurrence_count: 5,
          list_unresolved_occurrence_count: 1,
        }),
      ]),
    })

    renderRelationships()

    const repeated = await screen.findByTestId('cbl-source-relationship-107')
    expect(repeated).toHaveTextContent('Adaptation · partial overlap')
    expect(repeated).toHaveTextContent('1 repeated in your list')
    expect(repeated).not.toHaveTextContent('Exact match')

    const incomplete = screen.getByTestId('cbl-source-relationship-108')
    expect(incomplete).toHaveTextContent('Incomplete comparison')
    expect(incomplete).toHaveTextContent('1 unresolved in your list')
    expect(incomplete).not.toHaveTextContent('Exact match')
  })

  it('states the empty result plainly', async () => {
    handlers[RELATIONSHIPS] = () => ({ data: responseFor([]) })

    renderRelationships()

    expect(
      await screen.findByText('No existing list matches, overlaps or is linked to this source.'),
    ).toBeInTheDocument()
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
  })

  it('keeps a failed check auxiliary and retries it', async () => {
    const user = userEvent.setup()
    let attempts = 0
    handlers[RELATIONSHIPS] = () =>
      ++attempts === 1
        ? { status: 503, data: { detail: 'temporarily unavailable' } }
        : { data: responseFor([relationship({})]) }

    renderRelationships()

    expect(
      await screen.findByText('Could not check your existing lists for this source right now.'),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Retry' }))

    await waitFor(() => expect(attempts).toBe(2))
    expect(await screen.findByTestId('cbl-source-relationship-100')).toHaveTextContent(
      'Exact match',
    )
  })
})
