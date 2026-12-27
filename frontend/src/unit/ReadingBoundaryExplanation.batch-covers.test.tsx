import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { ReadingBoundaryExplanation } from '../components/ReadingBoundaryExplanation'
import type { IssueCard } from '../services/issueCardsApi'
import type { BoundaryIssue, ReadingBoundaryExplanation as Explanation } from '../services/api-reading-boundaries'

function issue(overrides: Partial<BoundaryIssue> = {}): BoundaryIssue {
  return {
    issue_id: 9,
    thread_id: 2,
    thread_title: 'One Year In',
    issue_number: '1',
    label: 'One Year In #1',
    volume_label: 'One Year In (2025)',
    reading_lists: [],
    ...overrides,
  }
}

function explanation(overrides: Partial<Explanation> = {}): Explanation {
  return {
    thread_id: 1,
    state: 'available',
    summary: 'Saga #6 is available next.',
    blockers: [],
    ...overrides,
  }
}

function renderExplanation(props: Parameters<typeof ReadingBoundaryExplanation>[0]) {
  return render(
    <MemoryRouter>
      <ReadingBoundaryExplanation {...props} />
    </MemoryRouter>,
  )
}

describe('ReadingBoundaryExplanation batch cover lifecycle', () => {
  it('does not announce a missing cover while a declared batch is in flight', () => {
    renderExplanation({
      compact: true,
      cardsByIssue: new Map(),
      coversFromBatch: true,
      explanation: explanation({
        state: 'blocked',
        blockers: [{
          kind: 'hold', origin: 'reading_list', reason: 'Read the required issue first.',
          waiting_on: [issue({ issue_id: 9 })],
        }],
      }),
    })
    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Reading and ComicVine match actions for One Year In #1' })).toBeEnabled()
    expect(screen.queryByLabelText('No cover for One Year In #1')).not.toBeInTheDocument()
  })

  it('treats a settled batch omission as a final missing cover', () => {
    renderExplanation({
      compact: true,
      cardsByIssue: new Map(),
      coversFromBatch: true,
      coversSettled: true,
      explanation: explanation({
        state: 'blocked',
        blockers: [{
          kind: 'hold', origin: 'reading_list', reason: 'Read the required issue first.',
          waiting_on: [issue({ issue_id: 9 })],
        }],
      }),
    })
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toHaveAttribute(
      'aria-label', 'No cover for One Year In #1',
    )
  })

  it('treats a settled null card as a final missing cover', () => {
    const cardsByIssue = new Map<number, IssueCard>([
      [9, {
        issue_id: 9,
        thread_id: 2,
        thread_title: 'One Year In',
        issue_number: '1',
        status: 'unread',
        rating: null,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        cover_image_url: null,
      }],
    ])
    renderExplanation({
      compact: true,
      cardsByIssue,
      coversFromBatch: true,
      coversSettled: true,
      explanation: explanation({
        state: 'blocked',
        blockers: [{
          kind: 'hold', origin: 'reading_list', reason: 'Read the required issue first.',
          waiting_on: [issue({ issue_id: 9 })],
        }],
      }),
    })
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toHaveAttribute(
      'aria-label', 'No cover for One Year In #1',
    )
  })
})
