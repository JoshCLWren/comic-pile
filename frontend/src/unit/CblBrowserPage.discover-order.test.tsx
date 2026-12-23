import { fireEvent, screen } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { customCBLApi, type DefinitionSummary } from '../services/api-custom-cbl'
import {
  browsePage,
  renderPage,
  serveBrowse,
  source,
} from './CblBrowserPage.fixture'

/** Assert `first` precedes `second` in document order. */
function expectBefore(first: HTMLElement, second: HTMLElement) {
  expect(
    first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING,
    'expected the first element to precede the second in the document',
  ).toBeTruthy()
}

function definition(overrides: Partial<DefinitionSummary> = {}): DefinitionSummary {
  return {
    id: 42,
    definition_key: 'omega',
    name: 'Omega adapted',
    mode: 'strict',
    revision: 'r1',
    is_authority: false,
    authority_user_id: 1,
    created_at: 'v1',
    updated_at: 'v1',
    entry_count: 3,
    adopter_count: 1,
    my_resolved_entry_count: 1,
    my_unresolved_reference_count: 0,
    source_cbl_source_list_id: 91,
    source_path: 'Marvel/Omega.cbl',
    ...overrides,
  }
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('Discover section order (#7355 / A1-A2)', () => {
  it('puts one search field, Include my lists and the catalog before the shared panel', async () => {
    serveBrowse(
      browsePage({
        folders: [
          { name: 'Marvel', path: 'Marvel', direct_list_count: 1, total_list_count: 1 },
        ],
        items: [source],
        total: 1,
      }),
    )
    renderPage('/reading-lists?view=discover')

    const search = screen.getByLabelText('Search reading lists')
    const includeMine = screen.getByLabelText('Include my lists')
    const catalog = await screen.findByTestId('cbl-browse-results')
    const sharedToggle = screen.getByRole('button', { name: 'Show shared lists' })
    // One page-level h2 (the discovery landmark); the shared panel is a
    // subsection, not a second catalog heading.
    const sharedHeading = screen.getByRole('heading', { name: 'Shared Reading Lists', level: 3 })
    expect(screen.getAllByRole('heading', { level: 2 })).toHaveLength(1)
    expectBefore(catalog, sharedHeading)

    // The reader reaches browseable catalog folders and lists without first
    // hiding a shared panel (#7355 / A1-A2).
    expectBefore(search, includeMine)
    expectBefore(includeMine, catalog)
    expectBefore(catalog, sharedToggle)
  })

  it('keeps the catalog page token when a shared order links back to its source', async () => {
    serveBrowse(browsePage({ page: 2, has_previous: true, has_next: true }))
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({
      definitions: [definition()],
      next_page_token: null,
    })
    renderPage('/reading-lists?view=discover&page=2&token=page-two')

    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))

    const link = await screen.findByRole('link', { name: 'Omega' })
    const params = new URL(link.getAttribute('href') ?? '', 'http://localhost').searchParams
    expect(params.get('view')).toBe('discover')
    expect(params.get('page')).toBe('2')
    expect(params.get('token')).toBe('page-two')
    expect(params.get('list')).toBe('91')
  })
})
