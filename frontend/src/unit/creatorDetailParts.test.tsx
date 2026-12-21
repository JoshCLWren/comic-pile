import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { IssueRow } from '../pages/creators/creatorDetailParts'
import type { CreatorIssueRow } from '../services/api-creators'
import type { IssueCard } from '../services/issueCardsApi'
import { render, screen } from '../test/renderWithQueryClient'

function row(overrides: Partial<CreatorIssueRow> = {}): CreatorIssueRow {
  return {
    issue_id: 11,
    issue_number: '3',
    thread_id: 7,
    thread_title: 'Tom Strong',
    status: 'read',
    roles: ['writer'],
    effective_rating: null,
    rating_timestamp: null,
    sort_key: '11',
    ...overrides,
  }
}

function card(overrides: Partial<IssueCard> = {}): IssueCard {
  return {
    issue_id: 11,
    thread_id: 7,
    thread_title: 'Tom Strong',
    issue_number: '3',
    status: 'read',
    has_confirmed_identity: false,
    mapping_state: 'none',
    ...overrides,
  }
}

function setup(node: React.ReactNode) {
  return render(<MemoryRouter>{node}</MemoryRouter>)
}

describe('creator issue rows (#7630)', () => {
  it('shows an unread rated issue as unread instead of implying it was read', () => {
    setup(
      <ul>
        <IssueRow
          row={row({ status: 'unread', effective_rating: 3.5 })}
          showRating
          card={card({ status: 'unread', rating: 3.5 })}
        />
      </ul>,
    )

    expect(screen.getByText(/Unread · Rated 3.5/)).toBeInTheDocument()
    expect(screen.queryByText(/^Read ·/)).not.toBeInTheDocument()
  })

  it('keeps a read issue without a rating in the read state', () => {
    setup(
      <ul>
        <IssueRow row={row()} showRating={false} card={card({ rating: null })} />
      </ul>,
    )

    expect(screen.getByText(/^Read ·/)).toBeInTheDocument()
    expect(screen.queryByText(/Rated/)).not.toBeInTheDocument()
  })
})
