import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'

/**
 * The shared-definition lookup that CustomCBLBuilder offers an open list.
 *
 * A cold editor load must stay inside the established route request budgets
 * (#4503), so the catalog read is reader-initiated; swapping the shared editor
 * in must never silently discard a personal draft.
 */
const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  definitions: vi.fn(),
  definition: vi.fn(),
  overlaps: vi.fn(),
}))
vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return { ...actual, customCBLApi: mocks }
})
vi.mock('../services/api-cbl-sources', async () => {
  const actual = await vi.importActual<typeof import('../services/api-cbl-sources')>(
    '../services/api-cbl-sources',
  )
  return { ...actual, cblSourcesApi: { discover: vi.fn(), preview: vi.fn() } }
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
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

async function openOwnedList() {
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  mocks.list.mockResolvedValue([{ id: 9, name: existingList.name, description: existingList.description, mode: existingList.mode, issue_count: 2, updated_at: existingList.updated_at }])
  mocks.get.mockResolvedValue(existingList)
  mocks.definitions.mockResolvedValue({ definitions: [] })
})

describe('CustomCBLBuilder shared-definition check', () => {
  it('reads no catalog page until the reader asks, then says when the scan finds nothing', async () => {
    renderBuilder()
    await openOwnedList()

    expect(await screen.findByRole('button', { name: 'Check for a shared definition' })).toBeInTheDocument()
    expect(mocks.definitions).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Check for a shared definition' }))
    await waitFor(() => expect(mocks.definitions).toHaveBeenCalled())
    expect(await screen.findByText(/No shared definition matched this list/)).toBeInTheDocument()
  })

  it('hides the shared-definition check while the personal editor holds unsaved edits', async () => {
    renderBuilder()
    await openOwnedList()
    expect(await screen.findByRole('button', { name: 'Check for a shared definition' })).toBeInTheDocument()

    // Swapping in the shared editor must never silently discard a personal draft.
    fireEvent.change(await screen.findByLabelText('Name'), { target: { value: 'Renamed list' } })
    expect(screen.queryByRole('button', { name: 'Check for a shared definition' })).not.toBeInTheDocument()
    expect(mocks.definitions).not.toHaveBeenCalled()
  })
})