import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

/** Render the editor against the shared owned-list fixture. */
function renderBuilder() {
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
      <MemoryRouter>
        <CustomCBLBuilder planId={18} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.resetAllMocks()
  fetchCards.mockResolvedValue([])
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
    'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
<<<<<<< HEAD
=======
    // The builder reads the saved reader projection for position/eligibility (#6737).
    'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
>>>>>>> origin/main
  })
})

afterEach(() => {
<<<<<<< HEAD
  transport.restore()
=======
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
>>>>>>> origin/main
})

describe('CustomCBLBuilder canonical card coverage (#5905)', () => {
  it('never requests or renders a shared card for a search result without a canonical issue id', async () => {
    const user = userEvent.setup()
    transport.handlers['GET /api/v2/reading-lists/issue-candidates'] = () => ({ data: [
      {
        issue_id: 0,
        thread_id: 9010,
        series_name: 'Placeholder',
        issue_number: '1',
        status: 'unread',
      },
    ] })

    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    await user.type(
      await screen.findByLabelText('Search issues for custom CBL'),
      'Placeholder{Enter}',
    )

    const result = await screen.findByRole('button', { name: /Placeholder #1/ })
    expect(fetchCards).not.toHaveBeenCalledWith([0])
    expect(screen.queryByTestId(/^issue-card-trigger/)).not.toBeInTheDocument()

    // The result stays usable through its independent add flow; no fabricated
    // owned card appears before or after it is added to the list.
    await user.click(result)
    expect(screen.getByRole('status')).toHaveTextContent('Added Placeholder #1 to this list.')
    expect(screen.queryByTestId(/^issue-card-trigger/)).not.toBeInTheDocument()
  })
})
