import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import LibrarySearchPanel from '../components/LibrarySearchPanel'
import api from '../services/api'
import type { LibrarySearchResponse } from '../services/api-library-search'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

type SearchItem = LibrarySearchResponse['items'][number]

const SEARCH = 'GET /api/v2/library/issueMatches'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let searchPage: LibrarySearchResponse

const facets = {
  groups: [
    { kind: 'character', values: [] },
    { kind: 'team', values: [] },
  ],
  query: null,
}

const COVER = 'https://cdn.test/cover.png?token=x'

function item(overrides: Partial<SearchItem> & Pick<SearchItem, 'issue_id'>): SearchItem {
  return {
    thread_id: overrides.issue_id * 2,
    thread_title: `Series ${overrides.issue_id}`,
    issue_number: '1',
    status: 'unread',
    position: overrides.issue_id,
    image_url: COVER,
    publisher: null,
    cover_year: null,
    effective_tags: [],
    facets: [],
    ...overrides,
  }
}

function page(items: SearchItem[]): LibrarySearchResponse {
  return { items, next_page_token: null, scope: 'library' }
}

function renderPanel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <LibrarySearchPanel initialScope="library" />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

async function openPanel() {
  fireEvent.click(screen.getByTestId('library-search-toggle'))
  await screen.findByRole('heading', { name: 'Filters' })
}

function shelfIds(): string[] {
  return screen
    .queryAllByTestId('library-editorial-shelf-item')
    .map((entry) => entry.getAttribute('data-issue-id') ?? '')
}

function resultIds(): string[] {
  return screen
    .queryAllByTestId('library-search-result')
    .map((row) => row.getAttribute('data-issue-id') ?? '')
}

describe('Library editorial shelf (issue #6691)', () => {
  beforeEach(() => {
    sessionStorage.clear()
    localStorage.clear()
    searchPage = page([])
    ledger = installNetworkLedger(api, {
      handlers: {
        'GET /api/v2/library/facets': () => ({ data: facets }),
        [SEARCH]: () => ({ data: searchPage }),
      },
    })
  })

  afterEach(() => {
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('shows only the first qualifying publisher/decade group in result order', async () => {
    const dc1985 = item({ issue_id: 101, publisher: 'DC Comics', cover_year: 1985, thread_title: 'Saga of the Swamp Thing' })
    const marvel1992 = item({ issue_id: 201, publisher: 'Marvel', cover_year: 1992, thread_title: 'X-Men' })
    const unknownDate = item({ issue_id: 301, publisher: 'DC Comics', cover_year: null, thread_title: 'Unknown Date' })
    const dc1989 = item({ issue_id: 102, publisher: 'DC Comics', cover_year: 1989, thread_title: 'Hellblazer' })
    const marvel1993 = item({ issue_id: 202, publisher: 'Marvel', cover_year: 1993, thread_title: 'Daredevil' })
    // The owner-scoped response can never contain another reader's issue; a row
    // without owned cover art is the representable "not an owned cover" case.
    const noOwnedCover = item({ issue_id: 401, publisher: 'Image', cover_year: 2004, image_url: null })
    searchPage = page([dc1985, marvel1992, unknownDate, dc1989, marvel1993, noOwnedCover])

    renderPanel()
    await openPanel()

    const shelf = await screen.findByTestId('library-editorial-shelf')
    expect(within(shelf).getByRole('heading', { name: /DC Comics.*1980s/ })).toBeInTheDocument()
    expect(shelfIds()).toEqual(['101', '102'])

    // The other group, the unknown-date issue and the coverless row stay out.
    expect(within(shelf).queryByText('Marvel')).not.toBeInTheDocument()
    expect(within(shelf).queryByText(/Unknown Date/)).not.toBeInTheDocument()
    expect(within(shelf).queryByText(/Image/)).not.toBeInTheDocument()
    expect(within(shelf).queryByText(/1990s/)).not.toBeInTheDocument()

    // Ordinary search is unchanged: every owned row, including unknown dates.
    expect(resultIds()).toEqual(['101', '201', '301', '102', '202', '401'])
    expect(screen.getByRole('link', { name: 'Unknown Date #1' })).toBeInTheDocument()

    // The shelf is a projection of the loaded page, not another request.
    expect(ledger.requests().filter(request => `${request.method} ${request.path}` === SEARCH)).toHaveLength(1)
  })

  it('links shelf covers through the existing issue navigation', async () => {
    searchPage = page([
      item({ issue_id: 101, thread_id: 77, publisher: 'DC Comics', cover_year: 1985 }),
      item({ issue_id: 102, thread_id: 78, publisher: 'DC Comics', cover_year: 1989 }),
    ])
    renderPanel()
    await openPanel()

    const links = await screen.findAllByTestId('library-editorial-shelf-link')
    expect(links.map((link) => link.getAttribute('href'))).toEqual(['/thread/77', '/thread/78'])
  })

  it('omits the shelf when no publisher/decade group has two covered members', async () => {
    searchPage = page([
      item({ issue_id: 101, publisher: 'DC Comics', cover_year: 1985 }),
      item({ issue_id: 102, publisher: 'DC Comics', cover_year: null }),
      item({ issue_id: 201, publisher: 'Marvel', cover_year: 1992 }),
      item({ issue_id: 202, publisher: null, cover_year: 1993 }),
      item({ issue_id: 203, publisher: 'Image', cover_year: 2004, image_url: null }),
    ])
    renderPanel()
    await openPanel()

    await waitFor(() => expect(resultIds()).toHaveLength(5))
    expect(screen.queryByTestId('library-editorial-shelf')).not.toBeInTheDocument()
  })

  it('keeps the group that appears first even when a later group reaches two members sooner', async () => {
    searchPage = page([
      item({ issue_id: 201, publisher: 'Marvel', cover_year: 1992 }),
      item({ issue_id: 101, publisher: 'DC Comics', cover_year: 1985 }),
      item({ issue_id: 102, publisher: 'DC Comics', cover_year: 1989 }),
      item({ issue_id: 202, publisher: 'Marvel', cover_year: 1993 }),
    ])
    renderPanel()
    await openPanel()

    const shelf = await screen.findByTestId('library-editorial-shelf')
    expect(within(shelf).getByRole('heading', { name: /Marvel.*1990s/ })).toBeInTheDocument()
    expect(shelfIds()).toEqual(['201', '202'])
  })

  it('bounds a large group to six covers while preserving order', async () => {
    const members = Array.from({ length: 7 }, (_, index) =>
      item({ issue_id: 100 + index, publisher: 'DC Comics', cover_year: 1980 + index }),
    )
    searchPage = page(members)
    renderPanel()
    await openPanel()

    await screen.findByTestId('library-editorial-shelf')
    expect(shelfIds()).toEqual(['100', '101', '102', '103', '104', '105'])
  })
})
