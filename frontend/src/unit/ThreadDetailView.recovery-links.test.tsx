import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { BoundaryIssue, readingBoundariesApi } from '../services/api-reading-boundaries'
import type { IssueCard } from '../services/issueCardsApi'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

type BoundaryBatch = Awaited<ReturnType<typeof readingBoundariesApi.batch>>

let transport: ReadingListTransport
let servedBoundary: BoundaryBatch
let servedCard: Partial<IssueCard> | undefined
let servedStatus: 'active' | 'excluded' = 'active'

beforeEach(() => {
  // SAFETY: the boundary fixture supplies only the fields this view reads for the available state
  servedBoundary = {
    evaluator: 'enabled',
    threads: {
      1: {
        thread_id: 1,
        state: 'available',
        summary: 'Available now',
        blockers: [],
      },
    },
  } as BoundaryBatch
  servedCard = undefined
  servedStatus = 'active'
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({
      data: {
        id: 1, title: 'Saga', issues_remaining: 5,
        queue_position: servedStatus === 'excluded' ? 0 : 1,
        status: servedStatus, total_issues: null, notes: null,
      },
    }),
    'POST /api/v2/queue-exclusions:resumeReadingSeries': () => ({
      data: {
        thread_id: 1,
        removed_scopes: ['volume'],
        volume_exclusion_retained: false,
        restored_thread_ids: [1],
        list_skips_preserved: true,
      },
    }),
    'GET /api/v2/threads/1/issues': () =>
      ({ data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 } }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads': () => ({ data: { threads: [], next_page_token: null } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
    'POST /api/v2/reading-boundaries': () => ({ data: servedBoundary }),
    'POST /api/v2/threads:explainEligibility': () => ({
      data: { threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
    }),
    'POST /api/v2/issues/cards': (request) => {
      if (!servedCard) return { data: { items: [] } }
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return { data: { items: body.issue_ids.filter((id) => id === 56).map(() => servedCard) } }
    },
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
}

const defaultWaitingIssue: BoundaryIssue = {
  issue_id: 90,
  thread_id: 2,
  issue_number: '2',
  thread_title: 'Other',
  label: 'Other #2',
  reading_lists: [],
}

function blockedBoundary(
  reason: string,
  waitingOn: readonly BoundaryIssue[] = [defaultWaitingIssue],
): BoundaryBatch {
  // SAFETY: the blocked-boundary fixture supplies only the fields this view reads for the blocked state
  return {
    evaluator: 'enabled',
    threads: {
      1: {
        thread_id: 1,
        state: 'blocked',
        summary: 'Blocked',
        next: {
          issue: {
            issue_id: 56,
            thread_id: 1,
            issue_number: '105',
            thread_title: 'Saga',
            label: 'Saga #105',
            reading_lists: [],
          },
        },
        blockers: [{ kind: 'strict_order', origin: 'reading_list', reason, waiting_on: [...waitingOn] }],
      },
    },
  } as BoundaryBatch
}

it('shows Resume reading instead of Stop reading for a stopped series and resumes it (#7726)', async () => {
  servedStatus = 'excluded'
  const user = userEvent.setup()
  renderPage()

  expect(await screen.findByRole('button', { name: 'Resume reading Saga' })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: 'Stop reading Saga' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Resume reading Saga' }))

  await waitFor(() =>
    expect(transport.calls('POST /api/v2/queue-exclusions:resumeReadingSeries')).toHaveLength(1),
  )
  expect(
    jsonBody<{ thread_id: number }>(transport.calls('POST /api/v2/queue-exclusions:resumeReadingSeries')[0]!),
  ).toEqual({ thread_id: 1 })
  expect(await screen.findByTestId('toast-notification')).toHaveTextContent(
    'Resumed "Saga" at the top of My Comics.',
  )
})

describe('ThreadDetailView recovery links (#6158)', () => {
  it.each([
    { name: 'review-reading-order', boundary: blockedBoundary('Strict order in Julix: waiting on Other #2', [{ issue_id: 90, thread_id: 2, issue_number: '2', thread_title: 'Other', label: 'Other #2', reading_lists: [{ list_id: 12, name: 'Julix', mode: 'strict' }] }]), card: undefined, testId: 'recovery-review-reading-order', href: '/reading-lists/12', label: 'Review reading order' },
    { name: 'edit-blocked-prerequisite', boundary: blockedBoundary('Reader prerequisite: waiting on Other #55'), card: undefined, testId: 'recovery-edit-blocked-prerequisite', href: '/thread/2?prerequisites=1', label: 'Edit blocked reading step' },
    { name: 'map-exact-issue', boundary: blockedBoundary('Identity mapping is not confirmed'), card: { issue_id: 56, mapping_state: 'unmapped', has_confirmed_identity: false }, testId: 'recovery-map-exact-issue', href: '/thread/1?issue=56#issue-56', label: 'Match exact issue' },
    { name: 'fix-number-alias', boundary: blockedBoundary('Fix number alias for this issue'), card: { issue_id: 56, mapping_state: 'confirmed', has_confirmed_identity: true, issue_number_alias: '109', provider_issue_number: '109' }, testId: 'recovery-fix-number-alias', href: '/thread/1?issue=56#issue-56', label: 'Compare issue numbers' },
    { name: 'undo-bulk-action', boundary: blockedBoundary('Undo last bulk action'), card: undefined, testId: 'recovery-undo-bulk-action', href: '/history', label: 'Undo last bulk action' },
  ])('renders $name link in next-issue availability panel', async ({ boundary, card, testId, href, label }) => {
    servedBoundary = boundary
    servedCard = card
    renderPage()

    const link = await screen.findByTestId(testId)
    expect(link).toHaveTextContent(label)
    expect(link).toHaveAttribute('href', href)
    expect(link).toHaveClass('min-h-11')

    link.focus()
    expect(link).toHaveFocus()

    const panel = screen.getByLabelText('Next issue availability')
    panel.style.width = '390px'
    expect(link).toBeVisible()
  })

  it('renders no links for unknown reasons', async () => {
    servedBoundary = blockedBoundary('Something unrelated')
    renderPage()

    await screen.findByLabelText('Next issue availability')
    // wait for boundary to render
    await waitFor(() => expect(transport.calls('POST /api/v2/reading-boundaries')).not.toEqual([]))
    expect(screen.queryByTestId('recovery-review-reading-order')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-map-exact-issue')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-fix-number-alias')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-undo-bulk-action')).not.toBeInTheDocument()
  })
})
