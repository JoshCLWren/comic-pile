import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import ThreadDetailView from '../pages/ThreadDetailView'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

/**
 * #5952: after Save Changes completes, Edit Series must not ask to discard a
 * saved draft. For a migrated thread the issue count is server-derived, so a
 * completed issue edit changes `thread.issues_remaining` on refetch while the
 * draft still holds the count captured when the dialog opened. The dialog
 * stays mounted when Save left an Undo point, which is when the stale count
 * used to make a clean, saved draft look dirty.
 *
 * The real IssueToggleList runs against the shared transport double: the
 * queued Add is flushed by Save, its create response carries an
 * `undo_snapshot_id` (the real Undo-point source), and the refetched thread
 * reports the saved count.
 */

// SAFETY: fixtures supply only the fields this page reads. A tracked series
// starts at 5 remaining; a persisted edit moves the server value to 4.
const OPEN_THREAD = {
  id: 1,
  title: 'Saga',
  issues_remaining: 5,
  queue_position: 1,
  status: 'active',
  total_issues: 10,
  next_unread_issue_number: '6',
  notes: 'original note',
}
const SAVED_THREAD = { ...OPEN_THREAD, issues_remaining: 4, next_unread_issue_number: '7' }

let transport: ReadingListTransport
let servedThread: typeof OPEN_THREAD
let createResponses: LedgerResponse[]

beforeEach(() => {
  queryClient.clear()
  servedThread = OPEN_THREAD
  createResponses = []
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({ data: servedThread }),
    'PATCH /api/v2/threads/1': () => ({ data: {} }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 1, thread_id: 1, issue_number: '6', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
    'POST /api/v2/threads/1/issues': () =>
      (createResponses.length > 0
        ? createResponses.shift()!
        : { data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 } }),
    'POST /api/v2/threads/1/issues/preview': () => ({
      data: {
        thread_id: 1, thread_title: 'Saga', requested_strategy: 'safe_default',
        default_outcome: {
          strategy: 'safe_default', can_commit: true, preserves_existing_relative_order: true,
          before: [], after: [], added_issue_numbers: ['2'], graph: { status: 'ok', cycles: [] }, conflict_message: null,
        },
        numeric_resort_outcome: null,
      },
    }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/issues/1/dependencies': () => ({ data: { incoming: [], outgoing: [] } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
    'GET /api/v2/tags/effective/issues/1': () => ({
      data: { target_type: 'Issue', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/reading-boundaries': () => ({
      data: {
        evaluator: 'enabled',
        threads: { 1: { thread_id: 1, state: 'available', summary: 'Available now', blockers: [] } },
      },
    }),
    'POST /api/v2/threads:explainEligibility': () => ({
      data: { threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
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

async function openEditDialog(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  expect(await screen.findByLabelText('Notes')).toBeVisible()
}

describe('Thread detail Edit Series saved-draft dirty check (#5952)', () => {
  it('does not prompt to discard after a completed save when a toggle changed the server issue count', async () => {
    createResponses.push({
      data: {
        issues: [],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
        undo_snapshot_id: 42,
      },
    })
    const user = userEvent.setup()
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    await openEditDialog(user)
    await user.type(await screen.findByTestId('issue-add-input'), '2')
    await user.click(screen.getByTestId('issue-add-button'))
    await waitFor(() => expect(screen.getByTestId('edit-series-preview-modal')).toBeInTheDocument())
    await user.click(screen.getByTestId('confirm-preview-add'))
    expect(await screen.findByTestId('pending-creates')).toHaveTextContent('2')

    // The flushed edit persisted server-side; the saved thread now reports
    // the new count while the draft still holds the count captured on open.
    servedThread = SAVED_THREAD
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))
    await waitFor(() => expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1))
    await waitFor(() => expect(screen.getByText('6 issues of 10 issues read')).toBeInTheDocument())
    // Undo point keeps the dialog open after Save; only the Undo bar remains.
    expect(screen.getByTestId('edit-series-undo-bar')).toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'Edit Series' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
  })

  it('still prompts for a genuinely unsaved draft after a migrated thread save', async () => {
    const user = userEvent.setup()
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    await openEditDialog(user)
    await user.type(screen.getByDisplayValue('Saga'), ' renamed')

    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    const prompt = screen.getByRole('dialog', { name: 'Discard changes?' })
    expect(prompt).toBeInTheDocument()
    expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])

    await user.click(within(prompt).getByRole('button', { name: 'Keep editing' }))
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
    expect(screen.getByDisplayValue('Saga renamed')).toBeInTheDocument()
  })
})
