import { render, screen } from '@testing-library/react'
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
})
