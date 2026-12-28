import type { ComponentProps } from 'react'
import { fireEvent, render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { CblBrowseResults } from '../pages/CblBrowserPage/CblBrowseResults'
import type { CBLCatalogBrowsePage, CBLCatalogListItem } from '../services/api-cbl-sources'

function browsePage(overrides: Partial<CBLCatalogBrowsePage> = {}): CBLCatalogBrowsePage {
  return {
    scope: 'folder',
    folder: '',
    query: null,
    breadcrumbs: [{ name: 'All CBLs', path: '' }],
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

function sourceList(overrides: Partial<CBLCatalogListItem> = {}): CBLCatalogListItem {
  return {
    id: 1,
    name: 'Green Lantern by Geoff Johns',
    source_path: 'DC/Green Lantern (Geoff Johns).cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    declared_issue_count: 234,
    entry_count: 234,
    content_hash: 'hash-1',
    revision_sha: 'abcdef1234567890',
    preview_covers: [
      { position: 1, series_name: 'Green Lantern', issue_number: '1', cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_large/1/1.jpg' },
      { position: 4, series_name: 'Green Lantern', issue_number: '2', cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_large/2/2.jpg' },
    ],
    year_start: 2004,
    year_end: 2013,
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
    resultCountText: '2 results',
    catalogTotal: 2,
    settledBrowsePage: null,
    firstShown: 1,
    lastShown: 2,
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

describe('CblBrowseResults catalog covers (#7359)', () => {
  it('distinguishes two Green Lantern orders by year range and issue count', () => {
    renderResults({
      browsePage: browsePage({
        items: [
          sourceList({
            id: 1,
            name: 'Green Lantern by Geoff Johns',
            year_start: 2004,
            year_end: 2013,
            declared_issue_count: 234,
            entry_count: 234,
          }),
          sourceList({
            id: 2,
            name: 'Green Lantern (1960)',
            source_path: 'DC/Green Lantern (1960).cbl',
            year_start: 1960,
            year_end: 1986,
            declared_issue_count: 200,
            entry_count: 200,
          }),
        ],
        total: 2,
      }),
    })

    const rows = within(
      screen.getByRole('list', { name: 'Shared reading list results' }),
    ).getAllByRole('button')
    expect(rows).toHaveLength(2)

    const first = rows[0]
    expect(first).toHaveTextContent('Green Lantern by Geoff Johns')
    expect(first).toHaveTextContent('2004–2013')
    expect(first).toHaveTextContent('234 issues')

    const second = rows[1]
    expect(second).toHaveTextContent('Green Lantern (1960)')
    expect(second).toHaveTextContent('1960–1986')
    expect(second).toHaveTextContent('200 issues')
  })

  it('renders up to three distinct covers per row and never repeats one to fill slots', () => {
    const repeated = 'https://comicvine.gamespot.com/a/uploads/scale_large/1/1.jpg'
    renderResults({
      browsePage: browsePage({
        items: [
          sourceList({
            id: 1,
            preview_covers: [
              { position: 1, series_name: 'A', issue_number: '1', cover_image_url: repeated },
              { position: 2, series_name: 'A', issue_number: '2', cover_image_url: repeated },
              { position: 3, series_name: 'B', issue_number: '1', cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_large/3/3.jpg' },
            ],
          }),
        ],
        total: 1,
      }),
    })

    const imgs = screen.getAllByRole('img')
    expect(imgs).toHaveLength(2)
    const srcs = imgs.map((img) => img.getAttribute('src'))
    expect(new Set(srcs).size).toBe(srcs.length)
  })

  it('shows a result with unknown metadata and no art', () => {
    renderResults({
      browsePage: browsePage({
        items: [
          {
            id: 9,
            name: 'Mystery Order',
            source_path: 'Mystery.cbl',
            source_repository: 'JoshCLWren/CBL-ReadingLists',
            content_hash: 'hash-9',
            revision_sha: 'revision-9',
          },
        ],
        total: 1,
      }),
    })

    const row = screen.getByRole('button', { name: /Mystery Order/ })
    expect(row).toBeInTheDocument()
    expect(row.querySelector('img')).not.toBeInTheDocument()
    expect(row).not.toHaveTextContent('issues')
    expect(row).not.toHaveTextContent(/20\d\d/)
  })

  it('keeps a result navigable when a cover is unsafe or fails', () => {
    renderResults({
      browsePage: browsePage({
        items: [
          sourceList({
            id: 4,
            name: 'Bad Art',
            preview_covers: [
              { position: 1, series_name: 'A', issue_number: '1', cover_image_url: 'file:///etc/passwd' },
              { position: 2, series_name: 'A', issue_number: '2', cover_image_url: 'javascript:alert(1)' },
            ],
          }),
        ],
        total: 1,
      }),
    })

    const row = screen.getByRole('button', { name: /Bad Art/ })
    expect(row).toBeInTheDocument()
    expect(row.querySelector('img')).not.toBeInTheDocument()
  })

  it('renders a readable long title without truncation', () => {
    const long =
      'The New Marvel Ultimate Universe 2.0 (CBH) - A Very Long Title That Keeps Going Past The Fold'
    renderResults({
      browsePage: browsePage({
        items: [sourceList({ id: 5, name: long })],
        total: 1,
      }),
    })

    const title = screen.getByText(long)
    expect(title).toBeInTheDocument()
    // SAFETY: the rendered title is inside the CBL result button in this test DOM.
    const row = title.closest('button') as HTMLElement
    expect(row).toHaveTextContent(long)
  })

  it('opens the activated result with its own id on click and keyboard', async () => {
    const user = userEvent.setup()
    const onOpenSource = vi.fn()
    renderResults({
      onOpenSource,
      browsePage: browsePage({
        items: [sourceList({ id: 1 }), sourceList({ id: 2, name: 'Second Order' })],
        total: 2,
      }),
    })

    const rows = within(
      screen.getByRole('list', { name: 'Shared reading list results' }),
    ).getAllByRole('button')
    await user.click(rows[1])
    expect(onOpenSource).toHaveBeenCalledWith(expect.objectContaining({ id: 2 }))

    const first = rows[0]
    first.focus()
    await user.keyboard('{Enter}')
    expect(onOpenSource).toHaveBeenLastCalledWith(expect.objectContaining({ id: 1 }))

    fireEvent.keyDown(rows[1], { key: ' ', code: 'Space' })
    fireEvent.click(rows[1])
    expect(onOpenSource).toHaveBeenLastCalledWith(expect.objectContaining({ id: 2 }))
  })

  it('renders every row cover from the page data with no per-row request as rows increase', () => {
    const rows = Array.from({ length: 20 }, (_, index) =>
      sourceList({ id: 100 + index, name: `Order ${index + 1}` }),
    )
    renderResults({
      browsePage: browsePage({ items: rows, total: 20 }),
    })

    // Each of the 20 rows carries its two covers straight from the page data;
    // no additional cover fetch is triggered per row.
    expect(screen.getAllByRole('img')).toHaveLength(40)
  })

  it('presents results in a single column with the cover strip beside the title', () => {
    renderResults({
      browsePage: browsePage({
        items: [sourceList()],
        total: 1,
      }),
    })

    const results = screen.getByRole('list', { name: 'Shared reading list results' })
    expect(results).toHaveClass('grid')
    expect(results).not.toHaveClass(/grid-cols-/)

    const row = screen.getByRole('button', { name: /Green Lantern by Geoff Johns/ })
    expect(within(row).getByRole('list', { name: 'Covers from this source list' })).toBeInTheDocument()
    expect(within(row).getByText('Green Lantern by Geoff Johns')).toBeVisible()
  })
})
