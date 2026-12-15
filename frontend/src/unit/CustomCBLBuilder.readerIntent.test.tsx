import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { beforeEach, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'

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

vi.mock('../components/ReadingListReader', async () => {
  const { Link } = await import('react-router-dom')
  return {
    ReadingListReader: () => (
      <Link to="/reading-lists/9" data-testid="reader-review-order">
        Review reading order
      </Link>
    ),
  }
})

const syntheticList = {
  id: 9,
  user_id: 1,
  name: 'Synthetic List',
  description: '',
  mode: 'strict' as const,
  issue_count: 1,
  created_at: '2026-11-29T00:00:00Z',
  updated_at: '2026-11-29T00:00:00Z',
  entries: [{
    id: 1,
    position: 0,
    issue_id: 9001,
    thread_id: 4101,
    series_name: 'Synthetic Series',
    issue_number: '109',
    status: 'unread' as const,
    is_checkpoint: false,
    gate: 'none' as const,
    skipped: false,
  }],
}

function LocationProbe() {
  const location = useLocation()
  return <output data-testid="location">{location.pathname}{location.search}</output>
}

function renderReader() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 30_000 }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/reading-lists/9?view=reader']}>
        <Routes>
          <Route
            path="/reading-lists/:id"
            element={<CustomCBLBuilder initialListId={9} lockListSelection />}
          />
        </Routes>
        <LocationProbe />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('Reading List reader intent', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    mocks.list.mockResolvedValue([syntheticList])
    mocks.get.mockResolvedValue(syntheticList)
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  })

  it('reveals the editor when a recovery link returns to the same canonical route', async () => {
    const user = userEvent.setup()
    renderReader()

    expect(await screen.findByTestId('reader-review-order')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Close list reader' })).toBeVisible()
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/9?view=reader')
    const editorRow = (await screen.findByText('Synthetic Series #109')).closest(
      '[data-testid="reading-list-entry"]',
    )
    expect(editorRow).not.toBeNull()
    await waitFor(() => expect(editorRow).not.toHaveFocus())

    await user.click(screen.getByTestId('reader-review-order'))

    expect(screen.queryByTestId('reader-review-order')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Read this list' })).toBeVisible()
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/9')

    await user.click(screen.getByRole('button', { name: 'Read this list' }))
    expect(await screen.findByTestId('reader-review-order')).toBeVisible()
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/9?view=reader')
  })
})
