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
  return {
    ...actual,
    customCBLApi: mocks,
  }
})
const cblMocks = vi.hoisted(() => ({
  discover: vi.fn(),
  preview: vi.fn(),
}))
vi.mock('../services/api-cbl-sources', async () => {
  const actual = await vi.importActual<typeof import('../services/api-cbl-sources')>(
    '../services/api-cbl-sources',
  )
  return {
    ...actual,
    cblSourcesApi: cblMocks,
  }
})

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} onApplied={vi.fn()} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('CustomCBLBuilder shared issue card coverage (#5905)', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
  beforeEach(() => {
    vi.resetAllMocks()
    fetchCards.mockResolvedValue([])
    cblMocks.discover.mockResolvedValue([])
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
    mocks.searchIssues.mockResolvedValue([
      {
        issue_id: 40001,
        thread_id: 9101,
        series_name: 'Mutant X',
        issue_number: '1',
        status: 'unread',
      },
      // Source-only search rows without a canonical owned issue id stay on
      // the independent add flow and never mount the shared card.
      {
        issue_id: 0,
        thread_id: 9102,
        series_name: 'Mutant X',
        issue_number: '2',
        status: 'unread',
      },
    ])
  })

  it('shows the shared card only for a canonical owned issue id and keeps Add on every row', async () => {
    const user = userEvent.setup()
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    await user.type(await screen.findByLabelText('Search issues for custom CBL'), 'Mutant X{Enter}')

    expect(await screen.findByTestId('issue-card-trigger-40001')).toBeInTheDocument()
    expect(screen.queryByTestId('issue-card-trigger-0')).not.toBeInTheDocument()
    expect(screen.getAllByTestId(/issue-card-trigger-/)).toHaveLength(1)

    expect(
      screen.getByRole('button', { name: /Mutant X #1\s*Series ID 9101/ }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: /Mutant X #2\s*Series ID 9102/ }),
    ).toBeInTheDocument()
  })
})
