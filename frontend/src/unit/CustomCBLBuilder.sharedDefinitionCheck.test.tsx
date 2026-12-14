import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

/**
 * The shared-definition lookup that CustomCBLBuilder offers an open list.
 *
 * A cold editor load must stay inside the established route request budgets
 * (#4503), so the exact-ID lookup is reader-initiated (#6943); swapping the
 * shared editor in must never silently discard a personal draft.
 */
let transport: ReadingListTransport

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

async function openOwnedList() {
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
}

/** Exact-ID shared-definition lookups the reader triggered, at the transport. */
function definitionReads() {
  return transport.calls('GET /api/v2/reading-lists/9/shared-definition')
}

/** Catalog page reads, which the lookup must never issue (#6943). */
function catalogReads() {
  return transport.calls('GET /api/v2/globalCblDefinitions')
}

beforeEach(() => {
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
    'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
    // The builder reads the saved reader projection for position/eligibility (#6737).
    'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
    'GET /api/v2/reading-lists/9/shared-definition': () => ({ data: { definition: null } }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
  vi.restoreAllMocks()
})

describe('CustomCBLBuilder shared-definition check', () => {
  it('reads no catalog page until the reader asks, then states explicit absence', async () => {
    renderBuilder()
    await openOwnedList()

    expect(await screen.findByRole('button', { name: 'Check for a shared definition' })).toBeInTheDocument()
    expect(definitionReads()).toHaveLength(0)
    expect(catalogReads()).toHaveLength(0)
    fireEvent.click(screen.getByRole('button', { name: 'Check for a shared definition' }))
    await waitFor(() => expect(definitionReads().length).toBeGreaterThan(0))
    expect(await screen.findByText(/not linked to a shared definition/)).toBeInTheDocument()
    expect(catalogReads()).toHaveLength(0)
  })

  it('hides the shared-definition check while the personal editor holds unsaved edits', async () => {
    renderBuilder()
    await openOwnedList()
    expect(await screen.findByRole('button', { name: 'Check for a shared definition' })).toBeInTheDocument()

    // Swapping in the shared editor must never silently discard a personal draft.
    fireEvent.change(await screen.findByLabelText('Name'), { target: { value: 'Renamed list' } })
    expect(screen.queryByRole('button', { name: 'Check for a shared definition' })).not.toBeInTheDocument()
    expect(definitionReads()).toHaveLength(0)
  })
})
