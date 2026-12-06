import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import LibrarySearchPanel from '../components/LibrarySearchPanel'
import { librarySearchApi } from '../services/api-library-search'

vi.mock('../services/api-library-search', () => ({
  librarySearchApi: {
    facets: vi.fn(),
    search: vi.fn(),
  },
}))

const api = vi.mocked(librarySearchApi)

const facets = {
  groups: [
    {
      kind: 'character',
      values: [{ kind: 'character', value: '11', name: 'Batman', count: 2 }],
    },
    { kind: 'team', values: [] },
    { kind: 'creator', values: [] },
    { kind: 'story_arc', values: [] },
    {
      kind: 'tag',
      values: [{ kind: 'tag', value: '4', name: 'Favourite', count: 1 }],
    },
  ],
  query: null,
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <LibrarySearchPanel initialScope="queue" />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('LibrarySearchPanel (issue #5959)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.facets.mockResolvedValue(facets)
    api.search.mockResolvedValue({
      items: [
        {
          issue_id: 10,
          thread_id: 20,
          thread_title: 'Batman',
          issue_number: '1',
          status: 'unread',
          position: 1,
          image_url: 'https://cdn.test/original.png?token=x',
          effective_tags: [],
          facets: [{ kind: 'character', value: '11', name: 'Batman' }],
        },
      ],
      next_page_token: null,
      scope: 'queue',
    })
  })

  it('separates metadata facets from editable tags and filters the Queue with one bounded request', async () => {
    renderPanel()
    fireEvent.click(screen.getByTestId('library-search-toggle'))

    expect(await screen.findByText('Characters')).toBeInTheDocument()
    expect(screen.getByText('Your tags')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Batman/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Favourite/ })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    await waitFor(() =>
      expect(api.search).toHaveBeenCalledWith(
        expect.objectContaining({ scope: 'queue', character: '11', limit: 25 }),
      ),
    )
    const link = await screen.findByRole('link', { name: 'Batman #1' })
    expect(link).toHaveAttribute('href', '/thread/20')
    expect(document.querySelector('img')).toHaveAttribute(
      'src',
      'https://cdn.test/original.png?token=x',
    )
  })

  it('shows a clear empty state and clears filters', async () => {
    api.search.mockResolvedValueOnce({
      items: [],
      next_page_token: null,
      scope: 'queue',
    })
    renderPanel()
    fireEvent.click(screen.getByTestId('library-search-toggle'))
    fireEvent.change(screen.getByTestId('library-search-input'), {
      target: { value: 'NoSuchSeries' },
    })
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 350))
    })
    expect(
      await screen.findByText(/No comics match these filters/),
    ).toBeInTheDocument()
    fireEvent.click(screen.getByTestId('library-search-clear'))
    await waitFor(() =>
      expect(screen.getByTestId('library-search-input')).toHaveValue(''),
    )
  })

  it('handles facet/search errors, scope toggling, deselect, and result variants', async () => {
    api.facets.mockRejectedValueOnce(new Error('boom'))
    api.search
      .mockRejectedValueOnce(new Error('search boom'))
      .mockResolvedValueOnce({
        items: [
          {
            issue_id: 10,
            thread_id: 20,
            thread_title: 'Batman',
            issue_number: '1',
            status: 'unread',
            position: 1,
            image_url: null,
            effective_tags: [{ id: 4, name: 'Favourite', scope: 'global' }],
            facets: [{ kind: 'character', value: '11', name: 'Batman' }],
          },
        ],
        next_page_token: null,
        scope: 'library',
      })

    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <LibrarySearchPanel />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    fireEvent.click(screen.getByTestId('library-search-toggle'))
    expect(await screen.findByText(/Could not load filters/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByText('Characters')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Library' }))
    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    expect(await screen.findByText(/Search failed/)).toBeInTheDocument()
    fireEvent.click(screen.getAllByRole('button', { name: 'Retry' }).at(-1)!)

    expect(await screen.findByRole('link', { name: 'Batman #1' })).toBeInTheDocument()
    expect(screen.getByText('Batman · Favourite')).toBeInTheDocument()
    expect(document.querySelector('img')).toBeNull()

    // deselect the active facet (toggle off) then close the panel
    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    await waitFor(() => expect(screen.queryByText('Matches')).not.toBeInTheDocument())
    fireEvent.click(screen.getByTestId('library-search-toggle'))
    expect(screen.queryByTestId('library-search-input')).not.toBeInTheDocument()
  })
})
