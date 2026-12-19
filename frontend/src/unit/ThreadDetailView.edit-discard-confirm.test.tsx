import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

/**
 * Regression coverage for #4356 / MQA-QUEUE-008: closing a dirty Edit Series
 * draft with the dialog close control (×, Escape, backdrop) must ask whether
 * to discard; closing an unchanged draft asks nothing. The queue page dialog
 * already implements this (QueueModals); the thread detail page dialog must
 * match it.
 *
 * These tests render the real IssueToggleList inside the dialog against the
 * shared transport double (`installReadingListTransport`): the real hooks and
 * service singletons run, and every request the page makes is served.
 */

let transport: ReadingListTransport

const servedThread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 5,
  queue_position: 1,
  status: 'active',
  total_issues: 10,
  next_unread_issue_number: '3',
  notes: 'original note',
}

beforeEach(() => {
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({ data: servedThread }),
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
    'POST /api/v2/threads/1/issues': () => ({
      data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 },
    }),
    'POST /api/v2/threads/1/issues/preview': () => ({
      data: {
        thread_id: 1,
        thread_title: 'Saga',
        requested_strategy: 'safe_default',
        default_outcome: {
          strategy: 'safe_default',
          can_commit: true,
          preserves_existing_relative_order: true,
          before: [{ issue_id: 1, issue_number: '1', position: 1, is_new: false }],
          after: [
            { issue_id: 1, issue_number: '1', position: 1, is_new: false },
            { issue_id: null, issue_number: '7-8', position: 2, is_new: true },
          ],
          added_issue_numbers: ['7', '8'],
          graph: { status: 'ok', cycles: [] },
          conflict_message: null,
        },
        numeric_resort_outcome: null,
      },
    }),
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
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'unavailable' } }),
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
  return { user }
}

describe('Thread detail Edit Series discard confirmation (#4356)', () => {
  it('closes an unchanged draft without prompting', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user } = await openEditDialog()
    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Edit Series' })).not.toBeInTheDocument()
    expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])
  })

  it.each([
    ['Title', 'Saga', 'Saga updated'],
    ['Notes', 'original note', 'original note updated'],
  ])(
    'prompts when a dirty %s draft is closed with the dialog close control and keeps the draft when editing continues',
    async (_field, initialValue, expectedValue) => {
      renderPage()
      await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

      const { user } = await openEditDialog()
      await user.type(screen.getByDisplayValue(initialValue), ' updated')
      await user.click(screen.getByRole('button', { name: 'Close modal' }))

      const prompt = screen.getByRole('dialog', { name: 'Discard changes?' })
      expect(prompt).toBeInTheDocument()
      expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])

      await user.click(within(prompt).getByRole('button', { name: 'Keep editing' }))
      expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
      expect(screen.getByRole('dialog', { name: 'Edit Series' })).toBeInTheDocument()
      expect(screen.getByDisplayValue(expectedValue)).toHaveValue(expectedValue)
      expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])
    },
  )

  it('prompts when a dirty Notes draft is closed with Escape and discards only after confirmation', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user } = await openEditDialog()
    await user.type(screen.getByLabelText('Notes'), ' updated')
    await user.keyboard('{Escape}')

    const prompt = screen.getByRole('dialog', { name: 'Discard changes?' })
    expect(prompt).toBeInTheDocument()

    await user.click(within(prompt).getByRole('button', { name: 'Discard changes' }))
    expect(screen.queryByRole('dialog', { name: 'Edit Series' })).not.toBeInTheDocument()
    expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])
  })

  it('warns for a queued issue edit alone and discards only after confirmation', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const { user } = await openEditDialog()
    const addInput = await screen.findByTestId('issue-add-input')
    await user.type(addInput, '7-8')
    await user.click(screen.getByTestId('issue-add-button'))
    await waitFor(() => expect(screen.getByTestId('edit-series-preview-modal')).toBeInTheDocument())
    await user.click(screen.getByTestId('confirm-preview-add'))
    expect(await screen.findByTestId('pending-creates')).toHaveTextContent('7-8')
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])

    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    const prompt = screen.getByRole('dialog', { name: 'Discard changes?' })
    expect(prompt).toBeInTheDocument()

    await user.click(within(prompt).getByRole('button', { name: 'Discard changes' }))
    expect(screen.queryByRole('dialog', { name: 'Edit Series' })).not.toBeInTheDocument()
    expect(transport.calls('POST /api/v2/threads/1/issues')).toEqual([])
    expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])
  })
})
