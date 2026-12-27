import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { ReadingBoundaryExplanation } from '../components/ReadingBoundaryExplanation'
import type { IssueCard } from '../services/issueCardsApi'
import type {
  BoundaryEditorTarget,
  BoundaryIssue,
  ReadingBoundaryExplanation as Explanation,
} from '../services/api-reading-boundaries'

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

describe('ReadingBoundaryExplanation', () => {
  it('shows a status while the canonical read is pending', () => {
    renderExplanation({ isPending: true })
    expect(screen.getByRole('status')).toHaveTextContent('Loading reading boundaries…')
  })

  it('shows a recoverable error and calls the retry handler', async () => {
    const onRetry = vi.fn()
    const user = userEvent.setup()
    renderExplanation({ isError: true, onRetry })

    expect(screen.getByRole('alert')).toHaveTextContent('Reading boundaries could not be loaded.')
    await user.click(screen.getByRole('button', { name: 'Retry reading boundaries' }))
    expect(onRetry).toHaveBeenCalledTimes(1)
  })

  it('falls back to the supplied legacy content when the evaluator is unavailable', () => {
    renderExplanation({
      explanation: explanation({ state: 'unavailable', summary: 'Canonical boundaries are not available.' }),
      fallback: <p>Legacy recorded prerequisites</p>,
    })

    expect(screen.queryByTestId('canonical-reading-boundary')).not.toBeInTheDocument()
    expect(screen.getByText('Legacy recorded prerequisites')).toBeInTheDocument()
  })

  it('renders the neutral unavailable copy without a fallback', () => {
    renderExplanation({ explanation: explanation({ state: 'unavailable' }) })
    expect(screen.getByText('Reading boundaries are unavailable.')).toBeInTheDocument()
  })

  it('renders multiple canonical blockers without legacy associations', () => {
    renderExplanation({
      explanation: explanation({
        state: 'blocked',
        summary: 'Saga #6 is waiting on 2 live requirements.',
        blockers: [
          {
            kind: 'hold',
            origin: 'reading_list',
            reason: 'Hold in Ultimate: waiting on One Year In #1',
            waiting_on: [issue()],
            editor: { kind: 'reading_list', list_id: 4, label: 'Ultimate' },
          },
          {
            kind: 'prerequisite',
            origin: 'reader_prerequisite',
            reason: 'Finish the previous issue first.',
            waiting_on: [],
            editor: { kind: 'prerequisite', thread_id: 1, label: 'Saga prerequisites' },
          },
        ],
      }),
    })

    const blockerList = screen.getByRole('list', { name: 'Active reading blockers' })
    expect(blockerList).toHaveTextContent('Hold in Ultimate: waiting on One Year In #1')
    expect(blockerList).toHaveTextContent('Finish the previous issue first.')
    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute(
      'href',
      '/thread/2?issue=9#issue-9',
    )
    expect(screen.getByRole('link', { name: 'Edit Ultimate' })).toHaveAttribute(
      'href',
      '/reading-lists/4',
    )
    expect(within(blockerList).getByRole('link', { name: 'Edit Saga prerequisites' })).toHaveAttribute(
      'href',
      '/thread/1?prerequisites=1',
    )
    expect(screen.queryByText('Historical associations — not active blockers')).not.toBeInTheDocument()
  })

  it('renders one requirement line plus an additional gate without repeating the Issue', () => {
    renderExplanation({
      explanation: explanation({
        state: 'blocked',
        summary: 'Geiger #9 is waiting on 1 live requirement.',
        blockers: [
          {
            kind: 'hold',
            origin: 'reading_list',
            reason: 'Hold in QA LIST 20261029: read Redcoat #7 first',
            waiting_on: [issue({ issue_id: 31, thread_id: 11, thread_title: 'Redcoat', issue_number: '7', label: 'Redcoat #7' })],
            editor: { kind: 'reading_list', list_id: 20, label: 'QA LIST 20261029' },
          },
          {
            kind: 'strict_order',
            origin: 'reading_list',
            reason: 'Also gated by Strict order in Crossover order.',
            waiting_on: [],
            editor: { kind: 'reading_list', list_id: 21, label: 'Crossover order' },
          },
        ],
      }),
    })

    const blockerList = screen.getByRole('list', { name: 'Active reading blockers' })
    expect(blockerList).toHaveTextContent('Hold in QA LIST 20261029: read Redcoat #7 first')
    expect(blockerList).toHaveTextContent('Also gated by Strict order in Crossover order.')
    expect(within(blockerList).getAllByRole('link', { name: 'Open Redcoat issue #7' })).toHaveLength(1)
    expect(within(blockerList).getByRole('link', { name: 'Edit QA LIST 20261029' })).toHaveAttribute(
      'href',
      '/reading-lists/20',
    )
    expect(within(blockerList).getByRole('link', { name: 'Edit Crossover order' })).toHaveAttribute(
      'href',
      '/reading-lists/21',
    )
  })

  it('links each referenced Reading List by exact id when titles are duplicated', () => {
    renderExplanation({
      explanation: explanation({
        state: 'blocked',
        summary: 'Saga #6 is waiting on a strict order.',
        next: { issue: issue({ issue_id: 12, thread_id: 3, label: 'Saga #7' }), editor: { kind: 'issue', label: 'Saga #7' } },
        blockers: [{
          kind: 'strict_order',
          origin: 'reading_list',
          reason: 'Strict order in Shared name.',
          waiting_on: [issue({
            issue_id: 9,
            reading_lists: [
              { list_id: 12, name: 'Shared name', mode: 'strict' },
              { list_id: 99, name: 'Shared name', mode: 'loose' },
            ],
          })],
          editor: { kind: 'reading_list', list_id: 12, label: 'Shared name' },
        }],
      }),
    })

    expect(screen.queryByRole('list', { name: 'Reading lists for the next comic' })).not.toBeInTheDocument()
    const links = within(screen.getByRole('list', { name: 'Reading lists for prerequisite comics' })).getAllByRole('link')
    expect(links).toHaveLength(2)
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/reading-lists/12',
      '/reading-lists/99',
    ])
    expect(links.map((link) => link.textContent)).toEqual(['Shared name', 'Shared name'])
  })

  it('shows only the first actionable strict-order issue by default in compact mode', async () => {
    renderExplanation({
      compact: true,
      explanation: explanation({
        state: 'blocked',
        summary: 'Abe Sapien #8 is waiting on strict Mignolaverse order.',
        blockers: [{
          kind: 'strict_order',
          origin: 'reading_list',
          reason: 'Strict order in Mignolaverse: read Casualties #1 and every other earlier unread comic first',
          waiting_on: [
            issue({ issue_id: 117305, thread_id: 18847, thread_title: 'B.P.R.D.: Casualties', label: 'B.P.R.D.: Casualties #1' }),
            issue({ issue_id: 117306, thread_id: 18848, thread_title: 'Abe Sapien: The Haunted Boy', label: 'Abe Sapien: The Haunted Boy #1' }),
          ],
        }],
      }),
    })
    const first = screen.getByRole('link', { name: 'Open B.P.R.D.: Casualties issue #1' })
    expect(first).toBeVisible()
    const disclosure = screen.getByRole('button', { name: 'Show all reading requirements' })
    expect(disclosure).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByRole('link', { name: 'Open Abe Sapien: The Haunted Boy issue #1' })).not.toBeInTheDocument()
    expect(first.closest('p')).toHaveTextContent(/^Read B\.P\.R\.D\.: Casualties #1.* first\.$/)
    await userEvent.setup().click(disclosure)
    expect(screen.getByRole('button', { name: 'Hide all reading requirements' })).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByRole('link', { name: 'Open Abe Sapien: The Haunted Boy issue #1' })).toBeVisible()
  })

  it('uses the first actionable non-strict blocker when a strict blocker has no waiting issue', async () => {
    renderExplanation({
      compact: true,
      explanation: explanation({
        state: 'blocked',
        summary: 'Saga #6 has reading requirements.',
        blockers: [
          { kind: 'strict_order', origin: 'reading_list', reason: 'Strict order pending.', waiting_on: [] },
          {
            kind: 'hold',
            origin: 'reading_list',
            reason: 'Hold in Ultimate: read One Year In #1 first.',
            waiting_on: [issue()],
            editor: { kind: 'reading_list', list_id: 4, label: 'Ultimate' },
          },
        ],
      }),
    })

    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toBeVisible()
    expect(screen.getByRole('link', { name: 'Edit Ultimate' })).toHaveAttribute('href', '/reading-lists/4')
    expect(screen.queryByText('Strict order pending.')).not.toBeInTheDocument()
    const disclosure = screen.getByRole('button', { name: 'Show all reading requirements' })
    await userEvent.setup().click(disclosure)
    expect(screen.getByText('Strict order pending.')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Hide all reading requirements' }))
    expect(screen.queryByText('Strict order pending.')).not.toBeInTheDocument()
  })

  it('shows the original details when compact blockers lack an actionable issue', () => {
    renderExplanation({
      compact: true,
      explanation: explanation({
        state: 'blocked',
        summary: 'No issue identified.',
        blockers: [{ kind: 'prerequisite', origin: 'reader_prerequisite', reason: 'Resolve prerequisite.', waiting_on: [] }],
      }),
    })
    expect(screen.getByText('Resolve prerequisite.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Show all reading requirements' })).not.toBeInTheDocument()
  })

  it('does not show a blocker disclosure for an available issue in compact mode', () => {
    renderExplanation({ compact: true, explanation: explanation({ state: 'available', blockers: [] }) })
    expect(screen.getByText('Saga #6 is available next.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Show all reading requirements' })).not.toBeInTheDocument()
  })

  it('falls back to a hold when a strict blocker has no waiting issues', () => {
    renderExplanation({
      compact: true,
      explanation: explanation({
        state: 'blocked',
        summary: 'Reading order is blocked.',
        blockers: [
          { kind: 'strict_order', origin: 'reading_list', reason: 'Strict source has no actionable comic.', waiting_on: [] },
          { kind: 'hold', origin: 'reading_list', reason: 'Read One Year In first.', waiting_on: [issue()] },
        ],
      }),
    })
    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toBeVisible()
    expect(screen.queryByText('Strict source has no actionable comic.')).not.toBeInTheDocument()
  })

  it('prefers the strict reading frontier even when a hold blocker comes first', async () => {
    renderExplanation({
      compact: true,
      explanation: explanation({
        state: 'blocked',
        summary: 'Multiple reading requirements.',
        blockers: [
          { kind: 'hold', origin: 'reading_list', reason: 'Hold on One Year In.', waiting_on: [issue()] },
          {
            kind: 'strict_order',
            origin: 'reading_list',
            reason: 'Read Casualties before this series.',
            waiting_on: [issue({ issue_id: 117305, thread_id: 18847, thread_title: 'B.P.R.D.: Casualties', label: 'B.P.R.D.: Casualties #1' })],
          },
        ],
      }),
    })
    expect(screen.getByRole('link', { name: 'Open B.P.R.D.: Casualties issue #1' })).toBeVisible()
    expect(screen.queryByRole('link', { name: 'Open One Year In issue #1' })).not.toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Show all reading requirements' }))
    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toBeVisible()
  })

  it('renders no requirements list for a blocked compact response without blockers', () => {
    renderExplanation({ compact: true, explanation: explanation({ state: 'blocked', summary: 'Blocked without details.' }) })
    expect(screen.getByText('Blocked without details.')).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'Active reading blockers' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Show all reading requirements' })).not.toBeInTheDocument()
  })

  it('links the next issue to its editor target when the server supplies one', () => {
    renderExplanation({
      explanation: explanation({
        next: {
          issue: issue({ issue_id: 12, thread_id: 3, thread_title: 'Saga', issue_number: '7', label: 'Saga #7', volume_label: null }),
          editor: { kind: 'issue', thread_id: 3, issue_id: 12, label: 'Saga #7' },
        },
      }),
    })

    expect(screen.getByRole('link', { name: 'Open Saga issue #7' })).toHaveAttribute(
      'href',
      '/thread/3?issue=12#issue-12',
    )
    expect(screen.getByRole('link', { name: 'Edit Saga #7' })).toHaveAttribute(
      'href',
      '/thread/3?issue=12#issue-12',
    )
  })

  it('omits the next block when the evaluator has no next issue', () => {
    renderExplanation({ explanation: explanation({ next: null }) })
    expect(screen.queryByText(/^Next:/)).not.toBeInTheDocument()
  })

  it('appends a volume label only when the issue label does not already carry it', () => {
    renderExplanation({
      explanation: explanation({
        state: 'blocked',
        blockers: [
          {
            kind: 'hold',
            origin: 'reading_list',
            reason: 'Hold in Ultimate.',
            waiting_on: [
              issue({ label: 'One Year In #1', volume_label: 'One Year In' }),
              issue({ issue_id: 10, issue_number: '2', label: 'One Year In #2', volume_label: 'One Year In (2025)' }),
            ],
          },
        ],
      }),
    })

    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveTextContent(
      'One Year In #1',
    )
    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).not.toHaveTextContent(
      'One Year In #1 · One Year In',
    )
    expect(screen.getByRole('link', { name: 'Open One Year In issue #2' })).toHaveTextContent(
      'One Year In #2 · One Year In (2025)',
    )
  })

  it('skips an editor link whose descriptor has no routable target', () => {
    const unroutable: BoundaryEditorTarget = { kind: 'issue', label: 'Detached issue' }
    renderExplanation({
      explanation: explanation({
        state: 'blocked',
        blockers: [
          {
            kind: 'prerequisite',
            origin: 'reader_prerequisite',
            reason: 'Finish the previous issue first.',
            waiting_on: [],
            editor: unroutable,
          },
        ],
      }),
    })

    expect(screen.queryByRole('link', { name: 'Edit Detached issue' })).not.toBeInTheDocument()
  })
  it('reuses owner-batched covers for both canonical blocked and next issues without hiding source links', async () => {
    const blocked = issue({ issue_id: 9, thread_title: 'One Year In', issue_number: '1' })
    const next = issue({ issue_id: 12, thread_id: 3, thread_title: 'Saga', issue_number: '7', label: 'Saga #7' })
    const card = (item: BoundaryIssue, coverImageUrl: string): IssueCard => ({
      issue_id: item.issue_id,
      thread_id: item.thread_id,
      thread_title: item.thread_title,
      issue_number: item.issue_number,
      status: 'unread',
      rating: null,
      mapping_state: 'confirmed',
      has_confirmed_identity: true,
      cover_image_url: coverImageUrl,
    })
    renderExplanation({
      compact: true,
      cardsByIssue: new Map([
        [9, card(blocked, 'https://comicvine.example/one-year-in.jpg')],
        [12, card(next, 'https://comicvine.example/saga.jpg')],
      ]),
      explanation: explanation({
        state: 'blocked',
        summary: 'Saga #6 is waiting.',
        blockers: [{
          kind: 'strict_order',
          origin: 'reading_list',
          reason: 'Read One Year In #1 first.',
          waiting_on: [blocked],
        }],
        next: { issue: next, editor: { kind: 'issue', thread_id: 3, issue_id: 12, label: 'Saga #7' } },
      }),
    })

    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute(
      'href', '/thread/2?issue=9#issue-9',
    )
    expect(screen.getByRole('link', { name: 'Open Saga issue #7' })).toHaveAttribute(
      'href', '/thread/3?issue=12#issue-12',
    )
    expect(screen.getByRole('img', { name: 'Cover for One Year In #1' })).toHaveAttribute(
      'src', 'https://comicvine.example/one-year-in.jpg',
    )
    expect(screen.getByRole('img', { name: 'Cover for Saga #7' })).toHaveAttribute(
      'src', 'https://comicvine.example/saga.jpg',
    )
    const disclosure = screen.getByRole('button', { name: 'Show all reading requirements' })
    await userEvent.click(disclosure)
    expect(screen.getAllByRole('img', { name: 'Cover for One Year In #1' })).toHaveLength(2)
    await userEvent.click(screen.getByRole('button', { name: 'Hide all reading requirements' }))
    expect(screen.getAllByRole('img', { name: 'Cover for One Year In #1' })).toHaveLength(1)
  })

  it('keeps manual blocker action for a named issue even when its batch projection is absent', () => {
    renderExplanation({
      compact: true,
      cardsByIssue: new Map(),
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
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toHaveAttribute(
      'aria-label', 'No cover for One Year In #1',
    )
  })

})
