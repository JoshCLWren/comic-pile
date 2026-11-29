import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import SearchPage from '../pages/SearchPage'

const mocks = vi.hoisted(() => ({
  listThreads: vi.fn(),
  listCompleted: vi.fn(),
  listCBLs: vi.fn(),
  getCreators: vi.fn(),
}))

vi.mock('../services/api-threads', () => ({
  threadsApi: { list: mocks.listThreads, listCompleted: mocks.listCompleted },
}))
vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: { list: mocks.listCBLs },
}))
vi.mock('../services/api-creators', () => ({
  creatorsApi: { getList: mocks.getCreators },
}))
vi.mock('../utils/creatorKey', () => ({
  creatorRoutePath: (key: string) => `/creators/${encodeURIComponent(key)}`,
  parseCreatorKey: (key: string) => (key.startsWith('creator:') ? { kind: 'creator', id: key } : null),
}))
vi.mock('../hooks/useDebounce', () => ({
  useDebounce: <T,>(value: T) => value,
}))

function renderPage() {
  return render(<MemoryRouter><SearchPage /></MemoryRouter>)
}

describe('SearchPage', () => {
  beforeEach(() => {
    mocks.listThreads.mockReset()
    mocks.listCompleted.mockReset()
    mocks.listCBLs.mockReset()
    mocks.getCreators.mockReset()
  })

  it('prompts for a query before searching', () => {
    renderPage()
    expect(screen.getByRole('heading', { name: 'Search' })).toBeInTheDocument()
    expect(screen.getByText(/Enter a search term/i)).toBeInTheDocument()
  })

  it('shows categorized results for owned series, reading lists and creators', async () => {
    mocks.listThreads.mockResolvedValue({ threads: [{ id: 1, title: 'Saga', total_issues: 10 }], total: 1, next_page_token: null })
    mocks.listCompleted.mockResolvedValue({ threads: [{ id: 2, title: 'Saga Deluxe', total_issues: 2 }], total: 1, next_page_token: null })
    mocks.listCBLs.mockResolvedValue([{ id: 7, name: 'Saga Reading List', issue_count: 12, description: null, mode: 'strict', updated_at: '2026-01-01' }])
    mocks.getCreators.mockResolvedValue({ items: [{ canonical_creator_key: 'creator:1', display_name: 'Brian K. Vaughan', normalized_roles: ['writer'], ratings_count: 5, average_rating: 4.5 }], total: 1 })

    renderPage()
    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/Search your collection/i), 'Saga')

    await waitFor(() => expect(screen.getByRole('link', { name: /Saga Reading List/i })).toHaveAttribute('href', '/reading-lists/7'))
    expect(screen.getByRole('link', { name: /Brian K. Vaughan/i })).toHaveAttribute('href', '/creators/creator%3A1')
    expect(screen.getByRole('link', { name: /^SagaSeries$/ })).toHaveAttribute('href', '/thread/1')
    expect(screen.getByRole('link', { name: /^Saga DeluxeCompleted series$/ })).toHaveAttribute('href', '/thread/2')
  })

  it('shows retry when a category fails', async () => {
    mocks.listThreads.mockRejectedValue(new Error('boom'))
    mocks.listCompleted.mockResolvedValue({ threads: [], total: 0, next_page_token: null })
    mocks.listCBLs.mockResolvedValue([])
    mocks.getCreators.mockResolvedValue({ items: [], total: 0 })

    renderPage()
    const user = userEvent.setup()
    await user.type(screen.getByLabelText(/Search your collection/i), 'X')

    await waitFor(() => expect(screen.getByText(/Active series could not be loaded/i)).toBeInTheDocument())
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument()
  })
})
