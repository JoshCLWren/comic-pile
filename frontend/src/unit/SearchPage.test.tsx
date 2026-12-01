import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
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

  async function search(term: string) {
    renderPage()
    const user = userEvent.setup()
    // One change event keeps this to a single search: useDebounce is mocked to pass through,
    // so typing character by character would issue one request per keystroke.
    fireEvent.change(screen.getByLabelText(/Search your collection/i), { target: { value: term } })
    return user
  }

  function resolveAllEmpty() {
    mocks.listThreads.mockResolvedValue({ threads: [], total: 0, next_page_token: null })
    mocks.listCompleted.mockResolvedValue({ threads: [], total: 0, next_page_token: null })
    mocks.listCBLs.mockResolvedValue([])
    mocks.getCreators.mockResolvedValue({ items: [], total: 0 })
  }

  it('shows an empty message in every category when nothing matches', async () => {
    resolveAllEmpty()
    await search('zzz')

    await waitFor(() => expect(screen.getByText('No matching comics or series found.')).toBeInTheDocument())
    expect(screen.getByText('No matching Reading Lists found.')).toBeInTheDocument()
    expect(screen.getByText('No matching creators found.')).toBeInTheDocument()
    expect(screen.getAllByText('0 results')).toHaveLength(3)
  })

  it('retries both series lookups when active and completed series both fail', async () => {
    resolveAllEmpty()
    mocks.listThreads.mockRejectedValue(new Error('active down'))
    mocks.listCompleted.mockRejectedValue(new Error('completed down'))
    const user = await search('Saga')

    const series = await screen.findByRole('region', { name: 'Comics & series' })
    await waitFor(() => expect(within(series).getByText('Could not load this category.')).toBeInTheDocument())
    expect(mocks.listThreads).toHaveBeenCalledTimes(1)
    expect(mocks.listCompleted).toHaveBeenCalledTimes(1)

    await user.click(within(series).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(mocks.listThreads).toHaveBeenCalledTimes(2))
    expect(mocks.listCompleted).toHaveBeenCalledTimes(2)
  })

  it('keeps active results visible and retries only the failed completed lookup', async () => {
    resolveAllEmpty()
    mocks.listThreads.mockResolvedValue({ threads: [{ id: 1, title: 'Saga', total_issues: 10 }], total: 1, next_page_token: null })
    mocks.listCompleted.mockRejectedValue(new Error('completed down'))
    const user = await search('Saga')

    await waitFor(() => expect(screen.getByText(/Completed series could not be loaded/i)).toBeInTheDocument())
    expect(screen.getByRole('link', { name: /^SagaSeries$/ })).toHaveAttribute('href', '/thread/1')
    expect(screen.getByText('1 result')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(mocks.listCompleted).toHaveBeenCalledTimes(2))
    expect(mocks.listThreads).toHaveBeenCalledTimes(1)
  })

  it('keeps completed results visible and retries only the failed active lookup', async () => {
    resolveAllEmpty()
    mocks.listThreads.mockRejectedValue(new Error('active down'))
    mocks.listCompleted.mockResolvedValue({ threads: [{ id: 2, title: 'Saga Deluxe', total_issues: 2 }], total: 1, next_page_token: null })
    const user = await search('Saga')

    await waitFor(() => expect(screen.getByText(/Active series could not be loaded/i)).toBeInTheDocument())
    expect(screen.getByRole('link', { name: /^Saga DeluxeCompleted series$/ })).toHaveAttribute('href', '/thread/2')

    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(mocks.listThreads).toHaveBeenCalledTimes(2))
    expect(mocks.listCompleted).toHaveBeenCalledTimes(1)
  })

  it('retries the Reading Lists category on its own and uses singular issue wording', async () => {
    resolveAllEmpty()
    mocks.listCBLs.mockRejectedValueOnce(new Error('lists down'))
    const user = await search('Saga')

    const lists = await screen.findByRole('region', { name: 'Reading Lists' })
    await waitFor(() => expect(within(lists).getByText('Could not load this category.')).toBeInTheDocument())
    mocks.listCBLs.mockResolvedValue([{ id: 9, name: 'Saga Solo', issue_count: 1, description: null, mode: 'strict', updated_at: '2026-01-01' }])

    await user.click(within(lists).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(within(lists).getByRole('link', { name: /Saga Solo/ })).toHaveAttribute('href', '/reading-lists/9'))
    expect(within(lists).getByText('1 issue')).toBeInTheDocument()
    expect(mocks.listCBLs).toHaveBeenCalledTimes(2)
  })

  it('retries the creators category and renders unparseable creator keys as plain rows', async () => {
    resolveAllEmpty()
    mocks.getCreators.mockRejectedValueOnce(new Error('creators down'))
    const user = await search('Vaughan')

    const creators = await screen.findByRole('region', { name: 'Creators' })
    await waitFor(() => expect(within(creators).getByText('Could not load this category.')).toBeInTheDocument())
    mocks.getCreators.mockResolvedValue({
      items: [
        { canonical_creator_key: 'legacy-key', display_name: 'Unlinked Creator', normalized_roles: [], ratings_count: 0, average_rating: null },
        { canonical_creator_key: 'creator:2', display_name: 'Linked Creator', normalized_roles: ['writer', 'artist'], ratings_count: 1, average_rating: 4 },
      ],
      total: 2,
    })

    await user.click(within(creators).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(within(creators).getByText('Unlinked Creator')).toBeInTheDocument())
    expect(within(creators).getByText('Creator')).toBeInTheDocument()
    expect(within(creators).queryByRole('link', { name: /Unlinked Creator/ })).not.toBeInTheDocument()
    expect(within(creators).getByRole('link', { name: /Linked Creator/ })).toHaveAttribute('href', '/creators/creator%3A2')
    expect(within(creators).getByText('writer, artist')).toBeInTheDocument()
    expect(mocks.getCreators).toHaveBeenCalledTimes(2)
  })
})

