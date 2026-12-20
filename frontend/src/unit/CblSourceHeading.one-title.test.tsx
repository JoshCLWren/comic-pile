import { cleanup, render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it } from 'vitest'
import { CblSourceHeading } from '../components/CblSourceHeading'
import {
  entry,
  preview,
  renderPage,
  searchFor,
  selectSource,
} from './CblBrowserPage.fixture'

afterEach(() => {
  cleanup()
})

describe('CblSourceHeading one title and compact overview', () => {
  it('shows one source title, real scope metadata, and one compact overlap summary', async () => {
    const user = userEvent.setup()
    const richPreview = preview({
      entries: [
        entry({
          cbl_position: 1,
          cbl_entry_id: 101,
          series_name: 'Green Lantern',
          series_group_id: 'gl-2005',
          issue_number: '1',
          volume_year: 2005,
          publication_year: 2004,
        }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 102,
          series_name: 'Green Lantern Corps',
          series_group_id: 'glc-2005',
          issue_number: '1',
          volume_year: 2005,
          publication_year: 2005,
          adoption_class: 'missing_importable',
          adoption_decision: 'would_create_missing',
          adopted: true,
          resolved_issue_id: null,
          canonical_issue_id: null,
          resolution_status: 'no_owned_issue_for_comicvine_id',
        }),
        entry({
          cbl_position: 3,
          cbl_entry_id: 103,
          series_name: 'Green Lantern',
          series_group_id: 'gl-2005',
          issue_number: '2',
          volume_year: 2005,
          publication_year: 2013,
          adoption_class: 'missing_importable',
          adoption_decision: 'would_create_missing',
          adopted: true,
          resolved_issue_id: null,
          canonical_issue_id: null,
          resolution_status: 'no_owned_issue_for_comicvine_id',
        }),
      ],
      summary: {
        reused_existing_count: 1,
        missing_would_create_count: 2,
        final_adopted_count: 3,
        final_adopted_order: [1, 2, 3],
        reused_existing_positions: [1],
        missing_would_create_positions: [2, 3],
      },
    })

    renderPage()
    await searchFor(user)
    await selectSource(user, richPreview)

    const heading = screen.getByRole('heading', { name: 'Ultimate Universe' })
    const section = heading.closest('section')
    expect(section).not.toBeNull()
    if (!section) return

    expect(within(section).getAllByRole('heading', { name: 'Ultimate Universe' })).toHaveLength(1)
    expect(within(section).getAllByText('Ultimate Universe')).toHaveLength(1)
    expect(within(section).getByTestId('cbl-source-meta')).toHaveTextContent(
      '3 comics · 2 series · 2004–2013',
    )

    expect(within(section).getAllByText(/already in ComicPile/i)).toHaveLength(1)
    expect(within(section).getAllByText(/will be added/i)).toHaveLength(1)
    expect(section).toHaveTextContent('3 entries · 1 already in ComicPile · 2 will be added')
    expect(within(section).getByTestId('cbl-adoption-summary')).toBeInTheDocument()
    expect(within(section).queryByText('Final list size')).not.toBeInTheDocument()
    expect(within(section).queryByText('Entries')).not.toBeInTheDocument()
    expect(within(section).getByText('Need attention').nextElementSibling).toHaveTextContent('0')
  })

  it('does not repeat the title as a linked list name or invent missing years', () => {
    const sparsePreview = preview({
      entries: [
        entry({ publication_year: null, volume_year: null }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 102,
          issue_number: '2',
          publication_year: null,
          volume_year: null,
          adoption_class: 'missing_importable',
          adoption_decision: 'would_create_missing',
          adopted: true,
          resolved_issue_id: null,
          canonical_issue_id: null,
          resolution_status: 'no_owned_issue_for_comicvine_id',
        }),
      ],
    })

    render(
      <CblSourceHeading
        title="Ultimate Universe"
        preview={sparsePreview}
        ownedListId={900}
        ownedListName="Ultimate Universe"
        choicesRestored={false}
      />,
    )

    expect(screen.getAllByRole('heading', { name: 'Ultimate Universe' })).toHaveLength(1)
    expect(screen.getAllByText('Ultimate Universe')).toHaveLength(1)
    expect(screen.getByTestId('cbl-source-meta')).toHaveTextContent('2 comics · 1 series')
    expect(screen.getByTestId('cbl-source-meta').textContent).not.toMatch(/\d{4}/)
    expect(screen.getByTestId('cbl-owned-list')).toHaveTextContent(
      'Previously added. Linked to your Reading List.',
    )
    expect(screen.getByTestId('cbl-owned-list')).not.toHaveTextContent('Ultimate Universe')
    expect(screen.getByTestId('cbl-owned-list')).not.toHaveTextContent('#900')
  })

  it('names a distinct linked Reading List without exposing its numeric ID', () => {
    render(
      <CblSourceHeading
        title="Ultimate Universe"
        preview={preview()}
        ownedListId={900}
        ownedListName="My Ultimate List"
        choicesRestored
      />,
    )

    const owned = screen.getByTestId('cbl-owned-list')
    expect(owned).toHaveTextContent(
      'Previously added. Linked to your Reading List “My Ultimate List”.',
    )
    expect(owned).toHaveTextContent('were restored')
    expect(owned).not.toHaveTextContent('#900')
    expect(owned).not.toHaveTextContent('Reading List #')
  })
})
