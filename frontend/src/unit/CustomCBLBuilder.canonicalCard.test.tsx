import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  create: vi.fn(),
  update: vi.fn(),
  delete: vi.fn(),
  searchIssues: vi.fn(),
  apply: vi.fn(),
  exportXml: vi.fn(),
}))

vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return { ...actual, customCBLApi: mocks }
})

const cblMocks = vi.hoisted(() => ({ discover: vi.fn(), preview: vi.fn() }))

vi.mock('../services/api-cbl-sources', async () => {
  const actual = await vi.importActual<typeof import('../services/api-cbl-sources')>(
    '../services/api-cbl-sources',
  )
  return { ...actual, cblSourcesApi: cblMocks }
})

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
  mocks.list.mockResolvedValue([
    {
      id: 9,
      name: existingList.name,
      description: existingList.description,
      mode: existingList.mode,
      issue_count: 2,
      updated_at: existingList.updated_at,
    },
  ])
  mocks.get.mockResolvedValue(existingList)
})

describe('CustomCBLBuilder canonical card coverage (#5905)', () => {
  it('never requests or renders a shared card for a search result without a canonical issue id', async () => {
    const user = userEvent.setup()
    mocks.searchIssues.mockResolvedValue([
      {
        issue_id: 0,
        thread_id: 9010,
        series_name: 'Placeholder',
        issue_number: '1',
        status: 'unread',
      },
    ])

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
