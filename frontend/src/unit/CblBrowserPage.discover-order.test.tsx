import { screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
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
})
