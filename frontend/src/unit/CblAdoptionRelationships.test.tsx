import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { CblAdoptionRelationships } from '../components/CblAdoptionRelationships'
import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'

function relationship(
  overrides: Partial<CBLSourceReadingListRelationship> = {},
): CBLSourceReadingListRelationship {
  return {
    definition_id: 700,
    reading_list_id: 4815,
    reading_list_name: 'Absolute Universe',
    relationship: 'adaptation',
    occurrence_status: 'partial',
    list_occurrence_count: 105,
    source_occurrence_count: 100,
    ordered_common_occurrence_count: 76,
    list_only_occurrence_count: 29,
    source_only_occurrence_count: 24,
    repeated_list_occurrence_count: 0,
    repeated_source_occurrence_count: 0,
    list_unresolved_occurrence_count: 0,
    source_unresolved_occurrence_count: 0,
    explicitly_linked: false,
    source_link_status: 'unlinked',
    ...overrides,
  }
}

function renderRelationships(value: CBLSourceReadingListRelationship) {
  return render(
    <MemoryRouter>
      <CblAdoptionRelationships relationships={[value]} />
    </MemoryRouter>,
  )
}

describe('CblAdoptionRelationships plain-language copy', () => {
  it('names the existing list and keeps the stable ID only in the review link', () => {
    const { container } = renderRelationships(relationship())

    const notice = screen.getByTestId('cbl-adoption-relationships')
    expect(notice).toHaveTextContent('Your existing list “Absolute Universe”')
    expect(notice).not.toHaveTextContent('4815')
    expect(notice).not.toHaveTextContent('Reading List #')
    expect(container).not.toHaveTextContent('#4815')

    const review = screen.getByRole('link', { name: 'Review “Absolute Universe”' })
    expect(review).toHaveAttribute('href', '/reading-lists/4815')
  })

  it('uses plain fallback copy without exposing the numeric ID when the list has no name', () => {
    const { container } = renderRelationships(relationship({ reading_list_name: '' }))

    const notice = screen.getByTestId('cbl-adoption-relationships')
    expect(notice).toHaveTextContent('Your existing Reading List')
    expect(notice).not.toHaveTextContent('4815')
    expect(notice).not.toHaveTextContent('Reading List #')
    expect(container).not.toHaveTextContent('#4815')
    expect(screen.getByRole('link', { name: 'Review your Reading List' })).toHaveAttribute(
      'href',
      '/reading-lists/4815',
    )
  })

  it('explains partial overlap in plain language and that adding creates a separate list', () => {
    renderRelationships(relationship())

    const consequences = screen.getByTestId('cbl-relationship-consequences')
    expect(consequences).toHaveTextContent(
      'This source shares 76 issues with your list in the same order.',
    )
    expect(consequences).toHaveTextContent(
      '29 issues in your list are not in this source, and 24 issues in this source are not in your list.',
    )
    expect(consequences).toHaveTextContent(
      'Adding this source here makes a separate new Reading List. Your existing list, its order, waits, skips and manual additions stay as they are.',
    )
    expect(consequences).not.toHaveTextContent('4815')
    expect(consequences).not.toHaveTextContent(/\b\d{3,}\b/)
  })

  it('explains a reordered adaptation without claiming unmatched issues are shared', () => {
    renderRelationships(relationship({
      occurrence_status: 'reordered',
      list_occurrence_count: 76,
      source_occurrence_count: 76,
      ordered_common_occurrence_count: 70,
      list_only_occurrence_count: 6,
      source_only_occurrence_count: 6,
    }))

    const consequences = screen.getByTestId('cbl-relationship-consequences')
    expect(consequences).toHaveTextContent(
      'This source shares 70 issues with your list, but in a different order.',
    )
    expect(consequences).toHaveTextContent('6 issues in your list are not in this source')
    expect(consequences).toHaveTextContent('6 issues in this source are not in your list')
    expect(consequences).toHaveTextContent(
      'Adding this source here makes a separate new Reading List.',
    )
  })

  it('discloses consequential conflicts for an incomplete comparison', () => {
    renderRelationships(relationship({
      relationship: 'incomplete',
      occurrence_status: 'incomplete',
      ordered_common_occurrence_count: 2,
      list_unresolved_occurrence_count: 1,
    }))

    expect(screen.getByTestId('cbl-relationship-consequences')).toHaveTextContent(
      'Some issues could not be matched (1 issue in your list), so this source may share more issues with your list than the counts show.',
    )
    expect(screen.getByTestId('cbl-relationship-consequences')).toHaveTextContent(
      'Adding this source here makes a separate new Reading List.',
    )
  })

  it('discloses repeats, unresolved issues and an earlier linked revision', () => {
    renderRelationships(relationship({
      repeated_source_occurrence_count: 2,
      repeated_list_occurrence_count: 1,
      list_unresolved_occurrence_count: 1,
      source_unresolved_occurrence_count: 2,
      explicitly_linked: true,
      source_link_status: 'linked_revision_changed',
    }))

    const consequences = screen.getByTestId('cbl-relationship-consequences')
    expect(consequences).toHaveTextContent(
      'Some issues are unresolved (1 issue in your list and 2 issues in this source), so the comparison may be incomplete.',
    )
    expect(consequences).toHaveTextContent('This source lists 2 issues more than once.')
    expect(consequences).toHaveTextContent('Your list includes 1 repeated issue.')
    expect(consequences).toHaveTextContent(
      'Your list is linked to an earlier revision of this source.',
    )
  })
})
