import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, useLocation } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { ReadingListReferenceLinks } from '../components/ReadingListReferenceLinks'
import type {
  BoundaryIssue,
  ReadingBoundaryExplanation,
} from '../services/api-reading-boundaries'
import {
  readingListHref,
  readingListReferencesFromBoundary,
  readingListReferencesFromIssues,
} from '../utils/readingListReferences'

function issue(readingLists: BoundaryIssue['reading_lists']): BoundaryIssue {
  return {
    issue_id: 9,
    thread_id: 2,
    thread_title: 'One Year In',
    issue_number: '1',
    label: 'One Year In #1',
    reading_lists: readingLists,
  }
}

function LocationProbe() {
  const location = useLocation()
  return <output data-testid="location">{location.pathname}{location.search}</output>
}

describe('reading list reference routing', () => {
  it('builds an exact-id href only for a safe positive list id', () => {
    expect(readingListHref(12)).toBe('/reading-lists/12')
    expect(readingListHref(0)).toBeNull()
    expect(readingListHref(-3)).toBeNull()
    expect(readingListHref(1.5)).toBeNull()
    expect(readingListHref(Number.MAX_SAFE_INTEGER + 1)).toBeNull()
    expect(readingListHref(null)).toBeNull()
  })

  it('keeps duplicate titles as separate links and deduplicates only by id', () => {
    const references = readingListReferencesFromIssues([
      issue([
        { list_id: 12, name: 'Shared name', mode: 'strict' },
        { list_id: 99, name: 'Shared name', mode: 'loose' },
      ]),
      issue([{ list_id: 12, name: 'Shared name', mode: 'strict' }]),
    ])

    expect(references).toEqual([
      { listId: 12, name: 'Shared name' },
      { listId: 99, name: 'Shared name' },
    ])
  })

  it('skips unroutable ids instead of inventing a different list', () => {
    expect(readingListReferencesFromIssues([
      issue([
        { list_id: 0, name: 'Stale', mode: 'strict' },
        { list_id: 41, name: 'Owned', mode: 'strict' },
      ]),
    ])).toEqual([{ listId: 41, name: 'Owned' }])
  })

  it('collects memberships from both the next and waiting comics', () => {
    const explanation: ReadingBoundaryExplanation = {
      thread_id: 1,
      state: 'blocked',
      summary: 'Waiting on a strict order.',
      next: {
        issue: issue([{ list_id: 7, name: 'Next list', mode: 'strict' }]),
        editor: { kind: 'issue', label: 'Next', thread_id: 2, issue_id: 9 },
      },
      blockers: [{
        kind: 'strict_order',
        origin: 'reading_list',
        reason: 'Strict order in Waiting list.',
        waiting_on: [issue([{ list_id: 8, name: 'Waiting list', mode: 'strict' }])],
        editor: { kind: 'reading_list', list_id: 8, label: 'Waiting list' },
      }],
    }

    expect(readingListReferencesFromBoundary(explanation)).toEqual([
      { listId: 7, name: 'Next list' },
      { listId: 8, name: 'Waiting list' },
    ])
    expect(readingListReferencesFromBoundary({ ...explanation, state: 'unavailable' })).toEqual([])
    expect(readingListReferencesFromBoundary(null)).toEqual([])
  })

  it('renders one labeled deep link per membership with duplicate titles intact', async () => {
    const user = userEvent.setup()
    render(
      <MemoryRouter initialEntries={['/queue?filter=unread#thread-2']}>
        <ReadingListReferenceLinks
          references={[
            { listId: 12, name: 'Shared name' },
            { listId: 99, name: 'Shared name' },
            { listId: 0, name: 'Stale list' },
          ]}
        />
        <LocationProbe />
      </MemoryRouter>,
    )

    const links = screen.getAllByTestId('reading-order-reference-link')
    expect(links).toHaveLength(2)
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/reading-lists/12',
      '/reading-lists/99',
    ])
    expect(links.map((link) => link.textContent)).toEqual(['Shared name', 'Shared name'])
    expect(screen.queryByText('Stale list')).not.toBeInTheDocument()

    await user.keyboard('{Tab}')
    await user.keyboard('{Enter}')
    expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists/12')
  })

  it('does not render a group when every reference is unroutable', () => {
    render(
      <MemoryRouter>
        <ReadingListReferenceLinks references={[{ listId: -1, name: 'Gone' }]} />
      </MemoryRouter>,
    )
    expect(screen.queryByTestId('reading-order-references')).not.toBeInTheDocument()
  })
})
