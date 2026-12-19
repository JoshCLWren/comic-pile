import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

/**
 * Regression coverage for #3444: the thread page Edit dialog must defer issue
 * mutations until Save Changes, exactly like the Queue page Edit Series
 * dialog. These tests render the real IssueToggleList inside the dialog
 * against the shared transport double.
 */

let transport: ReadingListTransport
let createResponses: LedgerResponse[]

beforeEach(() => {
  createResponses = []
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({
      data: {
        id: 1,
        title: 'Saga',
        issues_remaining: 5,
        queue_position: 1,
        status: 'active',
        total_issues: 10,
        next_unread_issue_number: '3',
        notes: null,
      },
    }),
    'PATCH /api/v2/threads/1': () => ({ data: {} }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [
          { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
        ],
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
          before: [], after: [], added_issue_numbers: ['1'], graph: { status: 'ok', cycles: [] }, conflict_message: null,
        },
        numeric_resort_outcome: null,
      },
    }),
    'POST /api/v2/undo/snapshots/42/restore': () => ({ data: {} }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads': () => ({ data: { threads: [], next_page_token: null } }),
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

async function openEditDialog() {
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  expect(await screen.findByLabelText('Notes')).toBeVisible()
  const addInput = await screen.findByTestId('issue-add-input')
  return { user, addInput }
}

describe('ThreadDetailView Edit dialog defers issue Add until Save (#3444)', () => {
  it('queues an Add without sending a request and shows it as a pending draft', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, '10-12')
    await user.click(screen.getByTestId('issue-add-button'))
    await waitFor(() => expect(screen.getByTestId('edit-series-preview-modal')).toBeInTheDocument())
    await user.click(screen.getByTestId('confirm-preview-add'))

    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])
    expect(await screen.findByTestId('pending-creates')).toHaveTextContent('10-12')
  })

  it('sends the queued Add only when Save Changes is clicked', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, '2')
    await user.click(screen.getByTestId('issue-add-button'))
    await waitFor(() => expect(screen.getByTestId('edit-series-preview-modal')).toBeInTheDocument())
    await user.click(screen.getByTestId('confirm-preview-add'))
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])

    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    await waitFor(() => expect(transport.calls('POST /api/v2/threads/1/issues')).toHaveLength(1))
    expect(jsonBody(transport.calls('POST /api/v2/threads/1/issues')[0]!)).toEqual({
      issue_range: '2',
      strategy: 'safe_default',
    })
  })

  it('discards the queued Add when the dialog closes without saving', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, '7-8')
    await user.click(screen.getByTestId('issue-add-button'))
    await waitFor(() => expect(screen.getByTestId('edit-series-preview-modal')).toBeInTheDocument())
    await user.click(screen.getByTestId('confirm-preview-add'))
    expect(await screen.findByTestId('pending-creates')).toHaveTextContent('7-8')

    // A queued issue edit makes the draft unsaved, so the close control asks
    // before discarding (MQA-QUEUE-008 / #4356).
    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    const prompt = await screen.findByRole('dialog', { name: 'Discard changes?' })
    expect(prompt).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])

    await user.click(screen.getByRole('button', { name: 'Discard changes' }))
    expect(screen.queryByTestId('pending-creates')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])
  })
})

/**
 * Regression coverage for #3586 (consolidating #3633): the Edit Series Add
 * box must reject input that is not an issue instead of staging a phantom
 * pending issue chip.
 */
describe('ThreadDetailView Edit dialog rejects invalid issue entries (#3586)', () => {
  it.each([
    ['non-numeric garbage', 'abc'],
    ['a negative issue number', '-3'],
    ['a zero-width space', '\u200b'],
  ])('does not stage a pending chip for %s', async (_label, value) => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, value)
    expect(screen.getByTestId('issue-add-button')).toBeDisabled()
    await user.click(screen.getByTestId('issue-add-button'))
    expect(screen.queryByTestId('edit-series-preview-modal')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues/preview')).toEqual([])

    expect(screen.queryByTestId('pending-creates')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])
    expect(screen.getByTestId('issue-add-validation-error')).toBeInTheDocument()
  })

  it('keeps the Save button from persisting a rejected entry', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, 'abc')
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])
  })

  it('does not stage a pending chip for an entry that names no issue at all', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, ',')
    expect(screen.getByTestId('issue-add-button')).toBeDisabled()
    await user.click(screen.getByTestId('issue-add-button'))
    expect(screen.queryByTestId('edit-series-preview-modal')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues/preview')).toEqual([])

    expect(screen.queryByTestId('pending-creates')).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])
    expect(screen.getByTestId('issue-add-validation-error')).toBeInTheDocument()
  })

  it('keeps the Undo bar reachable after Save commits an undo point (#4654)', async () => {
    createResponses.push({
      data: {
        issues: [],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
        undo_snapshot_id: 42,
      },
    })
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user, addInput } = await openEditDialog()
    await user.type(addInput, '2')
    await user.click(screen.getByTestId('issue-add-button'))
    await user.click(await screen.findByTestId('confirm-preview-add'))
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    // The dialog must stay mounted: unmounting it would destroy the Undo bar.
    const undoBar = await screen.findByTestId('edit-series-undo-bar')
    expect(screen.getByRole('dialog', { name: 'Edit Series' })).toBeVisible()
    await user.click(screen.getByTestId('undo-edit-add'))
    await waitFor(() => expect(transport.calls('POST /api/v2/undo/snapshots/42/restore')).toHaveLength(1))
    await waitFor(() => expect(undoBar).not.toBeInTheDocument())
  })
})
