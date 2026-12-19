import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { customCBLApi } from '../services/api-custom-cbl'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

describe('Following entry points', () => {
  let transport: ReadingListTransport

  afterEach(() => {
    vi.restoreAllMocks()
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  function listSummaries(count: number) {
    return Array.from({ length: count }, (_, index) => ({
      id: index + 1,
      name: `List ${index + 1}`,
      description: null,
      mode: 'loose',
      issue_count: 0,
      updated_at: 'v1',
    }))
  }

  function renderFollowing(path = '/reading-lists') {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    function Probe() {
      const location = useLocation()
      const navigate = useNavigate()
      return (
        <>
          <output data-testid="following-location">{location.pathname}{location.search}</output>
          <button type="button" onClick={() => navigate(-1)}>Test back</button>
        </>
      )
    }
    return render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <Probe />
          <ReadingListEditorPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it('offers both actions once on an empty Following view and opens a focused new-list builder without writes', async () => {
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [] }),
    })
    renderFollowing()

    expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Following' })).toBeVisible()
    expect(screen.getAllByRole('link', { name: 'Add reading list' })).toHaveLength(1)
    expect(screen.getAllByRole('button', { name: 'Create custom list' })).toHaveLength(1)
    expect(screen.getByRole('link', { name: 'Add reading list' })).toHaveAttribute('href', '/reading-lists?view=discover')
    expect(screen.queryByLabelText('New custom CBL name')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Custom CBL')).not.toBeInTheDocument()
    expect(document.querySelectorAll('section[aria-labelledby="custom-cbl-heading"]')).toHaveLength(0)

    fireEvent.click(screen.getByRole('button', { name: 'Create custom list' }))
    expect(await screen.findByLabelText('New custom CBL name')).toHaveFocus()
    expect(document.querySelectorAll('section[aria-labelledby="custom-cbl-heading"]')).toHaveLength(1)
    expect(screen.queryByLabelText('Custom CBL')).not.toBeInTheDocument()
    expect(transport.ledger.requests().filter((request) => request.method !== 'GET')).toEqual([])

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByLabelText('New custom CBL name')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Create custom list' })).toHaveFocus()
    expect(transport.ledger.requests().filter((request) => request.method !== 'GET')).toEqual([])
  })

  it('pages 25 followed lists and returns from Discover to the same search, page and control', async () => {
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: listSummaries(25) }),
    })
    const sources = await import('../services/api-cbl-sources')
    vi.spyOn(sources.cblSourcesApi, 'browse').mockResolvedValue({
      scope: 'folder', folder: '', query: null, breadcrumbs: [], folders: [], items: [],
      page: 1, total: 0, catalog_total: 0, page_size: 50, total_pages: 1, has_next: false, has_previous: false,
    })
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [] })
    renderFollowing('/reading-lists?q=Gotham+%26+%23&page=2')

    expect(await screen.findByText('0 of 25 lists match “Gotham & #”')).toBeVisible()
    const discoverLink = screen.getByRole('link', { name: 'Search Discover for ‘Gotham & #’' })
    expect(discoverLink).toHaveAttribute('href', '/reading-lists?view=discover&q=Gotham+%26+%23')
    expect(screen.getByRole('button', { name: 'Clear search' })).toBeVisible()

    fireEvent.click(screen.getByRole('link', { name: 'Add reading list' }))
    const search = await screen.findByLabelText('Search shared lists and sources')
    await waitFor(() => expect(search).toHaveFocus())
    expect(screen.getByTestId('following-location')).toHaveTextContent('/reading-lists?view=discover')

    fireEvent.click(screen.getByRole('button', { name: 'Test back' }))
    await waitFor(() => expect(screen.getByTestId('following-location')).toHaveTextContent('/reading-lists?q=Gotham+%26+%23&page=2'))
    expect(await screen.findByLabelText('Search lists I follow')).toHaveValue('Gotham & #')
    await waitFor(() => expect(screen.getByRole('link', { name: 'Add reading list' })).toHaveFocus())
    expect(transport.ledger.requests().filter((request) => request.method !== 'GET')).toEqual([])
  })

  function renderRoutedFollowing(path = '/reading-lists') {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    function Probe() {
      const location = useLocation()
      return <output data-testid="following-location">{location.pathname}{location.search}</output>
    }
    return render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <Probe />
          <Routes>
            <Route path="/reading-lists" element={<ReadingListEditorPage />} />
            <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it('returns to the Following gallery after creating a list and opening All Reading Lists again', async () => {
    const created = {
      id: 12, name: 'New list', description: '', mode: 'strict', issue_count: 0,
      updated_at: 'v1', created_at: 'v1', user_id: 1, entries: [],
    }
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [] }),
      'POST /api/v2/reading-lists': () => ({ data: created }),
      'GET /api/v2/reading-lists/12': () => ({ data: created }),
      'GET /api/v2/reading-lists/12/reader': () => ({ data: { entries: [] } }),
      'GET /api/v2/reading-lists/12/abandonments': () => ({ data: { operations: [] } }),
      'GET /api/v2/reading-lists/12/replacement-snapshots/latest': () => ({
        status: 404, data: { detail: 'No reversible replacement' },
      }),
      'POST /api/v2/queue-exclusions/status:check': () => ({ data: { excluded_thread_ids: [], active_thread_ids: [6] } }),
      'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
      'GET /api/v2/releases/sources': () => ({ data: [] }),
      'GET /api/v2/releases/sources/candidates': () => ({ data: { candidates: [] } }),
      'GET /api/v2/releases/sync/status': () => ({ data: {} }),
    })
    renderRoutedFollowing()

    expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Create custom list' }))
    fireEvent.change(await screen.findByLabelText('New custom CBL name'), { target: { value: 'New list' } })
    fireEvent.click(screen.getByRole('button', { name: 'Create' }))

    expect(await screen.findByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    await waitFor(() => expect(screen.getByTestId('following-location')).toHaveTextContent('/reading-lists/12'))
    fireEvent.click(screen.getByRole('link', { name: 'All Reading Lists' }))

    expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Following' })).toBeVisible()
    expect(screen.getByTestId('following-location')).toHaveTextContent(/^\/reading-lists$/)
    expect(screen.queryByLabelText('New custom CBL name')).not.toBeInTheDocument()
  })

  it('shows the Following gallery after opening the builder and visiting Discover', async () => {
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [] }),
    })
    const sources = await import('../services/api-cbl-sources')
    vi.spyOn(sources.cblSourcesApi, 'browse').mockResolvedValue({
      scope: 'folder', folder: '', query: null, breadcrumbs: [], folders: [], items: [],
      page: 1, total: 0, catalog_total: 0, page_size: 50, total_pages: 1, has_next: false, has_previous: false,
    })
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [] })
    renderRoutedFollowing()

    fireEvent.click(screen.getByRole('button', { name: 'Create custom list' }))
    expect(await screen.findByLabelText('New custom CBL name')).toBeVisible()
    fireEvent.click(screen.getByRole('link', { name: 'Discover' }))
    await screen.findByLabelText('Search shared lists and sources')
    fireEvent.click(screen.getByRole('link', { name: 'Following' }))

    expect(await screen.findByText(/No saved Reading Lists yet/)).toBeVisible()
    expect(screen.getByRole('heading', { name: 'Following' })).toBeVisible()
    expect(screen.getByTestId('following-location')).toHaveTextContent(/^\/reading-lists$/)
    expect(screen.queryByLabelText('New custom CBL name')).not.toBeInTheDocument()
  })

  it('shows page two of 25 followed lists with the encoded search state preserved', async () => {
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: listSummaries(25) }),
    })
    renderFollowing('/reading-lists?page=2')

    expect(await screen.findByText('Showing 7–12 of 25')).toBeVisible()
    expect(screen.getByRole('link', { name: /List 7/ })).toBeVisible()
    expect(screen.queryByRole('link', { name: /List 1\b/ })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Next' }))
    expect(await screen.findByText('Showing 13–18 of 25')).toBeVisible()
    expect(screen.getByTestId('following-location')).toHaveTextContent('/reading-lists?page=3')
  })
})

