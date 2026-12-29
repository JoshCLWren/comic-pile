import type { ComponentProps } from 'react'
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { CblBrowseResults } from '../pages/CblBrowserPage/CblBrowseResults'
import type { CBLCatalogBrowsePage } from '../services/api-cbl-sources'

function browsePage(overrides: Partial<CBLCatalogBrowsePage> = {}): CBLCatalogBrowsePage {
  return {
    scope: 'folder',
    folder: '',
    query: null,
    breadcrumbs: [{ name: 'All shared reading lists', path: '' }],
    folders: [],
    items: [],
    page: 1,
    page_size: 50,
    total: 0,
    catalog_total: 0,
    total_pages: 0,
    has_next: false,
    has_previous: false,
    ...overrides,
  }
}

function renderResults(
  overrides: Partial<ComponentProps<typeof CblBrowseResults>> = {},
): ComponentProps<typeof CblBrowseResults> {
  const props: ComponentProps<typeof CblBrowseResults> = {
    folder: '',
    submittedQuery: '',
    page: 1,
    browsePage: browsePage(),
    browseIsPending: false,
    browseIsPlaceholderData: false,
    browseStale: false,
    catalogError: null,
    isCommitting: false,
    resultCountText: '',
    catalogTotal: 0,
    settledBrowsePage: null,
    firstShown: 0,
    lastShown: 0,
    resultCountPending: false,
    onClearSearch: vi.fn(),
    onRecoverCatalog: vi.fn(),
    onOpenFolder: vi.fn(),
    onOpenSource: vi.fn(),
    onOpenPage: vi.fn(),
    ...overrides,
  }
  render(<CblBrowseResults {...props} />)
  return props
}

describe('CblBrowseResults search context (#7355)', () => {
  it('labels a global search and keeps the originating folder path clickable', () => {
    const props = renderResults({
      folder: 'Marvel/Events',
      submittedQuery: 'Omega',
      browsePage: browsePage({ scope: 'search', query: 'Omega' }),
    })

    expect(screen.getByText('Searching all shared reading lists for “Omega”.')).toBeInTheDocument()
    const trail = screen.getByRole('navigation', { name: 'Shared reading list folder path' })
    expect(trail).toHaveTextContent('All shared reading lists')
    expect(trail).toHaveTextContent('Marvel')
    expect(trail).toHaveTextContent('Events')
    expect(trail).toHaveTextContent('search covers every folder')

    fireEvent.click(screen.getByRole('button', { name: 'Marvel' }))
    expect(props.onOpenFolder).toHaveBeenCalledWith('Marvel')
  })

  it('shows no folder trail for a global search started at the root', () => {
    renderResults({
      submittedQuery: 'Omega',
      browsePage: browsePage({ scope: 'search', query: 'Omega' }),
    })

    expect(screen.queryByRole('navigation', { name: 'Shared reading list folder path' })).not.toBeInTheDocument()
  })

  it('keeps the server breadcrumb for an ordinary folder browse', () => {
    const props = renderResults({
      folder: 'Marvel/Events',
      browsePage: browsePage({
        folder: 'Marvel/Events',
        breadcrumbs: [
          { name: 'All shared reading lists', path: '' },
          { name: 'Marvel', path: 'Marvel' },
          { name: 'Events', path: 'Marvel/Events' },
        ],
      }),
    })

    const trail = screen.getByRole('navigation', { name: 'Shared reading list folder path' })
    expect(trail).toHaveTextContent('Marvel')
    expect(screen.getByRole('button', { name: 'Events' })).toHaveAttribute('aria-current', 'page')

    fireEvent.click(screen.getByRole('button', { name: 'All shared reading lists' }))
    expect(props.onOpenFolder).toHaveBeenCalledWith('')
  })
})
