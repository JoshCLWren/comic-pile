import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

function renderCanonicalBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        gcTime: 5 * 60_000,
        refetchOnWindowFocus: false,
        retry: false,
      },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder /></MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('canonical Custom list deletion accessibility', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

  beforeEach(() => {
    vi.resetAllMocks()
    fetchCards.mockResolvedValue([])
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
      // The builder reads the saved reader projection for position/eligibility (#6737).
      'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
      'GET /api/v2/reading-lists/issue-candidates': () => ({ data: [] }),
      'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  const deletes = () => transport.calls('DELETE /api/v2/reading-lists/9')
  const listReads = () => transport.calls('GET /api/v2/reading-lists')

  it('keeps pending deletion focused and undismissable, then restores focus after success', async () => {
    let finishDelete: (() => void) | undefined
    let finishListRefresh: (() => void) | undefined
    transport.handlers['GET /api/v2/reading-lists'] = () => {
      if (listReads().length === 1) return { data: [listSummary(existingList)] }
      // The post-delete refresh stays in flight until the test settles it.
      return new Promise(resolve => {
        finishListRefresh = () => resolve({ data: [] })
      })
    }
    transport.handlers['DELETE /api/v2/reading-lists/9'] = () => new Promise(resolve => {
      finishDelete = () => resolve({ status: 204 })
    })

    renderCanonicalBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom list' }))
    fireEvent.change(await screen.findByLabelText('Custom list'), { target: { value: '9' } })
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()

    const listScopedReads = () => [
      transport.calls('GET /api/v2/reading-lists/9/reader').length,
      transport.calls('GET /api/v2/reading-lists/9/replacement-snapshots/latest').length,
    ]
    const readsBeforeDelete = listScopedReads()

    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    const dialog = screen.getByRole('dialog', { name: 'Delete custom list' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Delete custom list' }))
    await waitFor(() => expect(deletes()).toHaveLength(1))

    await waitFor(() => {
      expect(dialog).toHaveFocus()
      expect(within(dialog).getByRole('button', { name: 'Close modal' })).toBeDisabled()
      expect(within(dialog).getByRole('status')).toHaveTextContent('Deleting…')
    })
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(dialog).toBeInTheDocument()
    expect(deletes()).toHaveLength(1)

    await act(async () => {
      finishDelete?.()
    })
    // The mutation remains pending while the authoritative list cache refreshes.
    await waitFor(() => expect(listReads()).toHaveLength(2))
    expect(dialog).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: 'Close modal' })).toBeDisabled()

    await act(async () => {
      finishListRefresh?.()
    })
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('Custom list deleted.'))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Custom lists' })).toHaveFocus()
    // The deleted list is gone, so refreshing the caches must not ask for it again.
    expect(listScopedReads()).toEqual(readsBeforeDelete)
  })

  it('reports a delete authority conflict without linking the retired Plan relink route', async () => {
    transport.handlers['GET /api/v2/reading-lists'] = () => ({ data: [listSummary(existingList)] })
    transport.handlers['DELETE /api/v2/reading-lists/9'] = () => ({
      status: 409,
      data: {
        detail: 'Reading List is authoritative for Reading Plan "Ultimate Universe" (#10000019). Relink that plan before deleting the list; nothing was changed.',
      },
    })

    renderCanonicalBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom list' }))
    fireEvent.change(await screen.findByLabelText('Custom list'), { target: { value: '9' } })
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    const dialog = screen.getByRole('dialog', { name: 'Delete custom list' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Delete custom list' }))
    await waitFor(() => expect(deletes()).toHaveLength(1))

    expect(await within(dialog).findByText(/authoritative for Reading Plan/)).toBeInTheDocument()
    expect(within(dialog).queryByRole('link', { name: /Reading Plan/ })).toBeNull()
  })
})
