import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import LibrarySearchPanel from '../components/LibrarySearchPanel'
import { librarySearchApi } from '../services/api-library-search'
import type { LibrarySearchResponse } from '../services/api-library-search'
import { libraryPanelStorageKey } from '../components/librarySearchPanelState'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import type { AuthUser } from '../types'

type SearchItem = LibrarySearchResponse['items'][number]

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

const batmanItem: SearchItem = {
  issue_id: 10,
  thread_id: 20,
  thread_title: 'Batman',
  issue_number: '1',
  status: 'unread',
  position: 1,
  image_url: 'https://cdn.test/original.png?token=x',
  effective_tags: [],
  facets: [{ kind: 'character', value: '11', name: 'Batman' }],
}

function page(
  items: SearchItem[],
  next: string | null = null,
  scope = 'queue',
): LibrarySearchResponse {
  return { items, next_page_token: next, scope }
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

function authValue(userId: number | null): AuthContextValue {
  return {
    authState: {
      status: userId == null ? 'checking' : 'authenticated',
      isLoading: userId == null,
      user: userId == null ? null : ({ id: userId, username: `reader-${userId}` } as AuthUser),
      error: null,
      retryCount: 0,
      lastRetryAt: null,
    },
    isAuthenticated: userId != null,
    isLoading: userId == null,
    user: userId == null ? null : ({ id: userId, username: `reader-${userId}` } as AuthUser),
    login: async () => undefined,
    logout: () => undefined,
    revalidateSession: async () => undefined,
    recoverSession: async () => undefined,
    retryAuth: async () => undefined,
    clearAuthError: () => undefined,
  }
}

/** Mount the panel as the signed-in reader whose id scopes the stored state. */
function renderPanelAs(userId: number | null) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AuthContext.Provider value={authValue(userId)}>
          <LibrarySearchPanel initialScope="queue" />
        </AuthContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

async function openPanel() {
  fireEvent.click(screen.getByTestId('library-search-toggle'))
  await screen.findByRole('heading', { name: 'Characters' })
}

async function waitForDebouncedSearch() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 350))
  })
}

function resultIds(): string[] {
  return screen
    .queryAllByTestId('library-search-result')
    .map((row) => row.getAttribute('data-issue-id') ?? '')
}

describe('LibrarySearchPanel (issues #5959, #6645)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    sessionStorage.clear()
    localStorage.clear()
    api.facets.mockResolvedValue(facets)
    api.search.mockResolvedValue(page([batmanItem]))
  })

  it('separates metadata facets from editable tags and filters the Queue with one bounded request', async () => {
    renderPanel()
    await openPanel()

    expect(screen.getByText('Your tags')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Batman/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Favourite/ })).toBeInTheDocument()
    expect(api.facets).toHaveBeenCalledWith(expect.objectContaining({ limit: 12 }))

    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    await waitFor(() =>
      expect(api.search).toHaveBeenLastCalledWith(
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

  it('shows the active facet count and clears every filter', async () => {
    renderPanel()
    await openPanel()

    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    fireEvent.click(screen.getByRole('button', { name: /Favourite/ }))
    expect(await screen.findByTestId('library-search-active-count')).toHaveTextContent('2 active')

    fireEvent.change(screen.getByTestId('library-search-input'), {
      target: { value: 'Bat' },
    })
    await waitForDebouncedSearch()
    expect(screen.getByTestId('library-search-active-count')).toHaveTextContent('3 active')

    fireEvent.click(screen.getByTestId('library-search-clear'))
    await waitFor(() =>
      expect(screen.getByTestId('library-search-input')).toHaveValue(''),
    )
    expect(screen.queryByTestId('library-search-active-count')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Batman/ })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
    await waitFor(() =>
      expect(api.search).toHaveBeenLastCalledWith(
        expect.objectContaining({ scope: 'queue', limit: 25 }),
      ),
    )
    await waitFor(() => {
      const lastCall = api.search.mock.lastCall?.[0]
      expect(lastCall?.character).toBeUndefined()
      expect(lastCall?.tag).toBeUndefined()
      expect(lastCall?.q).toBeUndefined()
    })
  })

  it('shows a filtered no-match state distinct from an empty collection', async () => {
    api.search.mockResolvedValue(page([]))
    renderPanel()
    await openPanel()

    expect(await screen.findByTestId('library-search-empty-collection')).toHaveTextContent(
      /No owned comics in your Queue yet/,
    )
    expect(screen.queryByTestId('library-search-empty')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    expect(await screen.findByTestId('library-search-empty')).toHaveTextContent(
      /No owned comics match/,
    )
    expect(screen.queryByTestId('library-search-empty-collection')).not.toBeInTheDocument()
  })

  it('retries a failed facet load and combines several values of one facet', async () => {
    api.facets.mockRejectedValueOnce(new Error('offline'))
    renderPanel()
    fireEvent.click(screen.getByTestId('library-search-toggle'))
    expect(await screen.findByText(/Could not load filters/)).toBeInTheDocument()

    api.facets.mockResolvedValueOnce({
      groups: [
        {
          kind: 'character',
          values: [
            { kind: 'character', value: '11', name: 'Batman', count: 2 },
            { kind: 'character', value: '12', name: 'Robin', count: 1 },
          ],
        },
        { kind: 'team', values: [] },
      ],
      query: null,
    })
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))

    fireEvent.click(await screen.findByRole('button', { name: /Batman/ }))
    fireEvent.click(screen.getByRole('button', { name: /Robin/ }))
    await waitFor(() =>
      expect(api.search).toHaveBeenLastCalledWith(
        expect.objectContaining({ character: '11,12' }),
      ),
    )

    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    await waitFor(() =>
      expect(api.search).toHaveBeenLastCalledWith(
        expect.objectContaining({ character: '12' }),
      ),
    )

    fireEvent.click(screen.getByRole('button', { name: 'Library' }))
    await waitFor(() =>
      expect(api.search).toHaveBeenLastCalledWith(
        expect.objectContaining({ scope: 'library', character: '12' }),
      ),
    )
  })

  it('surfaces a failed search, retries it, and renders tag-only hits without a cover', async () => {
    api.search.mockRejectedValueOnce(new Error('offline'))
    renderPanel()
    await openPanel()
    expect(await screen.findByText(/Search failed/)).toBeInTheDocument()

    api.search.mockResolvedValueOnce(
      page([
        {
          issue_id: 12,
          thread_id: 22,
          thread_title: 'Batman',
          issue_number: '2',
          status: 'unread',
          position: 2,
          image_url: null,
          effective_tags: [{ id: 4, name: 'Favourite', scope: 'private' }],
          facets: [],
        },
      ]),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByRole('link', { name: 'Batman #2' })).toBeInTheDocument()
    expect(
      within(screen.getByTestId('library-search-result')).getByText('Favourite'),
    ).toBeInTheDocument()
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toHaveTextContent('No cover')
    expect(document.querySelector('img')).toBeNull()
  })

  it('keeps cached rows usable when loading a later page fails', async () => {
    api.search.mockImplementation((query = {}) =>
      query.page_token === 'p2'
        ? Promise.reject(new Error('offline'))
        : Promise.resolve(page([batmanItem], 'p2')),
    )
    renderPanel()
    await openPanel()
    expect(await screen.findByRole('link', { name: 'Batman #1' })).toBeInTheDocument()

    fireEvent.click(await screen.findByTestId('library-search-load-more'))
    expect(await screen.findByText(/Search failed/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Batman #1' })).toBeInTheDocument()

    api.search.mockResolvedValue(page([batmanItem]))
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.queryByText(/Search failed/)).not.toBeInTheDocument())
  })

  it('loads more pages without duplicating or reordering rows', async () => {
    const second = {
      ...batmanItem,
      issue_id: 12,
      thread_id: 22,
      issue_number: '3',
      thread_title: 'Robin',
    }
    const third = {
      ...batmanItem,
      issue_id: 13,
      thread_id: 23,
      issue_number: '4',
      thread_title: 'Nightwing',
    }
    api.search.mockImplementation((query = {}) =>
      Promise.resolve(
        query.page_token === 'p2'
          ? page([second, third])
          : page([batmanItem, second], 'p2'),
      ),
    )
    renderPanel()
    await openPanel()
    await waitFor(() => expect(resultIds()).toEqual(['10', '12']))

    fireEvent.click(await screen.findByTestId('library-search-load-more'))
    await waitFor(() => expect(resultIds()).toEqual(['10', '12', '13']))
    expect(screen.queryByTestId('library-search-load-more')).not.toBeInTheDocument()
  })

  it('returns to the same query, filters and row with focus restored', async () => {
    const view = renderPanel()
    await openPanel()
    fireEvent.change(screen.getByTestId('library-search-input'), {
      target: { value: 'Bat' },
    })
    await waitForDebouncedSearch()
    fireEvent.click(await screen.findByRole('button', { name: /Batman/ }))
    const link = await screen.findByRole('link', { name: 'Batman #1' })
    link.focus()
    fireEvent.click(link)

    view.unmount()
    renderPanel()

    const restored = await screen.findByRole('link', { name: 'Batman #1' })
    await waitFor(() => expect(restored).toHaveFocus())
    expect(screen.getByTestId('library-search-input')).toHaveValue('Bat')
    expect(await screen.findByRole('button', { name: /Batman/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(
      restored.closest('[data-testid="library-search-result"]'),
    ).toHaveAttribute('aria-current', 'true')
    await waitFor(() =>
      expect(api.search).toHaveBeenLastCalledWith(
        expect.objectContaining({ q: 'Bat', character: '11' }),
      ),
    )
  })

  it('reloads the pages needed to restore a row beyond the first page', async () => {
    const second = {
      ...batmanItem,
      issue_id: 12,
      thread_id: 22,
      issue_number: '3',
      thread_title: 'Robin',
    }
    api.search.mockImplementation((query = {}) =>
      Promise.resolve(
        query.page_token === 'p2' ? page([second]) : page([batmanItem], 'p2'),
      ),
    )
    const view = renderPanel()
    await openPanel()
    await waitFor(() => expect(resultIds()).toEqual(['10']))
    fireEvent.click(await screen.findByTestId('library-search-load-more'))
    await waitFor(() => expect(resultIds()).toEqual(['10', '12']))

    const link = screen.getByRole('link', { name: 'Robin #3' })
    link.focus()
    fireEvent.click(link)
    view.unmount()
    renderPanel()

    const restored = await screen.findByRole('link', { name: 'Robin #3' })
    await waitFor(() => expect(restored).toHaveFocus())
    expect(resultIds()).toEqual(['10', '12'])
  })

  it('keeps a fixed cover frame and falls back to text when art is missing or broken', async () => {
    api.search.mockResolvedValue(
      page([
        { ...batmanItem, issue_id: 14, thread_id: 24, image_url: null },
        { ...batmanItem, issue_id: 15, thread_id: 25, issue_number: '5' },
      ]),
    )
    renderPanel()
    await openPanel()

    const placeholders = await screen.findAllByTestId('comic-issue-cover-placeholder')
    expect(placeholders[0]).toHaveTextContent('No cover')
    const image = document.querySelector('img')
    expect(image).not.toBeNull()
    fireEvent.error(image!)
    await waitFor(() =>
      expect(screen.getAllByTestId('comic-issue-cover-placeholder')).toHaveLength(2),
    )
  })

  it('never writes Roll pending state while browsing or clearing', async () => {
    const rollKey = 'comicpile:roll-pending-selection:1'
    sessionStorage.setItem(rollKey, JSON.stringify({ threadId: 99, issueId: 7 }))
    localStorage.setItem('comic_pile_last_session_id_1', '99')

    renderPanelAs(1)
    await openPanel()
    fireEvent.click(screen.getByRole('button', { name: /Batman/ }))
    await screen.findByRole('link', { name: 'Batman #1' })
    fireEvent.change(screen.getByTestId('library-search-input'), {
      target: { value: 'Bat' },
    })
    await waitForDebouncedSearch()
    fireEvent.click(screen.getByTestId('library-search-clear'))

    expect(sessionStorage.getItem(rollKey)).toBe(
      JSON.stringify({ threadId: 99, issueId: 7 }),
    )
    expect(localStorage.getItem('comic_pile_last_session_id_1')).toBe('99')
    const panelStorage = sessionStorage.getItem(libraryPanelStorageKey(1))
    expect(panelStorage).not.toBeNull()
    expect(panelStorage).not.toContain('roll-pending')
  })

  it('scopes the persisted browse state to the signed-in reader', async () => {
    // Reader 1 browses, opens a row and leaves the panel mounted on /queue.
    const first = renderPanelAs(1)
    await openPanel()
    fireEvent.change(screen.getByTestId('library-search-input'), {
      target: { value: 'Bat' },
    })
    await waitForDebouncedSearch()
    fireEvent.click(await screen.findByRole('button', { name: /Batman/ }))
    const link = await screen.findByRole('link', { name: 'Batman #1' })
    link.focus()
    fireEvent.click(link)
    first.unmount()

    const readerOneState = sessionStorage.getItem(libraryPanelStorageKey(1))
    expect(readerOneState).not.toBeNull()
    expect(readerOneState).toContain('"draft":"Bat"')

    // A different reader signs in on the same tab: the previous reader's query,
    // facet selection and selected row must not reappear.
    const second = renderPanelAs(2)
    await openPanel()
    expect(screen.getByTestId('library-search-input')).toHaveValue('')
    expect(screen.getByRole('button', { name: /Batman/ })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
    const row = (await screen.findByRole('link', { name: 'Batman #1' })).closest(
      '[data-testid="library-search-result"]',
    )
    expect(row).not.toHaveAttribute('aria-current')
    await waitFor(() => {
      const lastCall = api.search.mock.lastCall?.[0]
      expect(lastCall?.q).toBeUndefined()
      expect(lastCall?.character).toBeUndefined()
    })
    expect(sessionStorage.getItem(libraryPanelStorageKey(1))).toBe(readerOneState)
    second.unmount()

    // Reader 1 signing back in still restores their own browse state.
    renderPanelAs(1)
    const restored = await screen.findByRole('link', { name: 'Batman #1' })
    await waitFor(() => expect(restored).toHaveFocus())
    expect(screen.getByTestId('library-search-input')).toHaveValue('Bat')
    expect(screen.getByRole('button', { name: /Batman/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(
      restored.closest('[data-testid="library-search-result"]'),
    ).toHaveAttribute('aria-current', 'true')
  })

  it('keeps an unknown server facet kind visible but read-only', async () => {
    api.facets.mockResolvedValueOnce({
      groups: [
        {
          kind: 'publisher',
          values: [{ kind: 'publisher', value: '9', name: 'DC', count: 3 }],
        },
        { kind: 'team', values: [] },
      ],
      query: 'DC',
    })
    renderPanel()
    fireEvent.click(screen.getByTestId('library-search-toggle'))

    expect(await screen.findByRole('heading', { name: 'publisher' })).toBeInTheDocument()
    expect(screen.getByText('DC')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /DC/ })).not.toBeInTheDocument()
    expect(screen.getByText(/No teams in your library yet/)).toBeInTheDocument()
  })

  it('renders the matches region beside the filters without nesting the list', async () => {
    renderPanel()
    await openPanel()

    const matches = await screen.findByRole('link', { name: 'Batman #1' })
    const list = matches.closest('ul')
    expect(list).not.toBeNull()
    if (!(list instanceof HTMLElement)) throw new Error('expected the matches list to render')
    expect(within(list).getAllByTestId('library-search-result')).toHaveLength(1)
    expect(screen.getByRole('heading', { name: 'Matches' })).toBeInTheDocument()
  })
})
