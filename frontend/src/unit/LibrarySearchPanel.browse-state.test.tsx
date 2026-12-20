/**
 * Persisted browse-state ownership for the owned Library search panel (#6645).
 *
 * The panel keeps its query, facet/tag selection and last opened row in
 * sessionStorage so a details round trip returns to the exact row. That state
 * is browser-owned reader state, so these cases pin down who may read it:
 * the signed-in reader only, never the next reader on the same tab, and never
 * Roll's own pending selection or session pointers.
 */
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import LibrarySearchPanel from '../components/LibrarySearchPanel'
import api from '../services/api'
import type { LibrarySearchResponse } from '../services/api-library-search'
import { libraryPanelStorageKey } from '../components/librarySearchPanelState'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import type { AuthUser } from '../types'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

type SearchItem = LibrarySearchResponse['items'][number]

const FACETS = 'GET /api/v2/library/facets'
const SEARCH = 'GET /api/v2/library/issueMatches'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** The query of the newest library search request, if any was sent. */
function lastSearchQuery() {
  return ledger
    .requests()
    .filter((request) => `${request.method} ${request.path}` === SEARCH)
    .at(-1)?.query
}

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

function page(items: SearchItem[]): LibrarySearchResponse {
  return { items, next_page_token: null, scope: 'queue' }
}

function authValue(userId: number | null): AuthContextValue {
  const user: AuthUser | null =
    userId == null ? null : { id: userId, username: `reader-${userId}`, is_admin: false }
  return {
    authState: {
      status: userId == null ? 'checking' : 'authenticated',
      isLoading: userId == null,
      user,
      error: null,
      retryCount: 0,
      lastRetryAt: null,
    },
    isAuthenticated: userId != null,
    isLoading: userId == null,
    user,
    login: async () => undefined,
    logout: () => undefined,
    revalidateSession: async () => undefined,
    recoverSession: async () => undefined,
    retryAuth: async () => undefined,
    clearAuthError: () => undefined,
  }
}

/** The panel tree for one auth state, so a test can re-render as auth settles. */
function panelTree(userId: number | null) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AuthContext.Provider value={authValue(userId)}>
          <LibrarySearchPanel initialScope="queue" />
        </AuthContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>
  )
}

/** Mount the panel as the signed-in reader whose id scopes the stored state. */
function renderPanelAs(userId: number | null) {
  return render(panelTree(userId))
}

async function openPanel() {
  fireEvent.click(screen.getByTestId('library-search-toggle'))
  await screen.findByRole('heading', { name: 'Characters' })
}

/** Wait until the debounced search for the typed draft has actually been sent (#7152). */
async function waitForDebouncedSearch() {
  await waitFor(() => expect(lastSearchQuery()?.q).toEqual(['Bat']))
}

describe('LibrarySearchPanel persisted browse state (#6645)', () => {
  beforeEach(() => {
    sessionStorage.clear()
    localStorage.clear()
    ledger = installNetworkLedger(api, {
      handlers: {
        [FACETS]: () => ({ data: facets }),
        [SEARCH]: () => ({ data: page([batmanItem]) }),
      },
    })
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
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
      const lastQuery = lastSearchQuery()
      expect(lastQuery).toBeDefined()
      expect(lastQuery?.q).toBeUndefined()
      expect(lastQuery?.character).toBeUndefined()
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

  it('re-reads the reader scope when auth settles after the panel mounts', async () => {
    // Reader 2 browsed earlier, so their own browse state is saved under their key.
    sessionStorage.setItem(
      libraryPanelStorageKey(2),
      JSON.stringify({
        open: true,
        draft: 'Robin',
        scope: 'library',
        selection: { character: '11' },
        selectedIssueId: null,
        pagesLoaded: 1,
        returnFocus: false,
      }),
    )

    // Degraded auth mounts the panel before the reader is resolved.
    const view = renderPanelAs(null)
    await openPanel()
    fireEvent.change(screen.getByTestId('library-search-input'), {
      target: { value: 'Anonymous draft' },
    })

    // Auth settles: the reader's saved state must replace the sessionless state
    // instead of the sessionless state being persisted under the reader key.
    view.rerender(panelTree(2))
    await waitFor(() =>
      expect(screen.getByTestId('library-search-input')).toHaveValue('Robin'),
    )
    expect(screen.getByRole('button', { name: 'Library' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Batman/ })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
    await waitFor(() => {
      const stored = sessionStorage.getItem(libraryPanelStorageKey(2))
      expect(stored).not.toBeNull()
      expect(JSON.parse(stored ?? '{}')).toMatchObject({
        draft: 'Robin',
        scope: 'library',
      })
    })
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
})