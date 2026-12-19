import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

/**
 * Regression coverage for #3444: the thread page Edit dialog flushes deferred
 * issue mutations through the real IssueToggleList before saving the thread,
 * mirroring the Queue page Edit Series dialog (#3309). Flush ordering is
 * asserted on the recorded transport sequence (read-marker POST before the
 * thread PATCH) instead of a mocked imperative handle.
 */

let transport: ReadingListTransport
let markerResponses: LedgerResponse[]

beforeEach(() => {
  markerResponses = []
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
        issues: [{ id: 1, thread_id: 1, issue_number: '6', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
    'POST /api/v2/issues/1/read-markers': () =>
      (markerResponses.length > 0 ? markerResponses.shift()! : { data: {} }),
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
  vi.restoreAllMocks()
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
  await screen.findByLabelText('Notes')
  return user
}

function sequenceOf(key: string): number {
  const request = transport.ledger.requests().find((entry) => `${entry.method} ${entry.path}` === key)
  return request?.sequence ?? Number.POSITIVE_INFINITY
}

describe('ThreadDetailView Edit dialog deferred flush (#3444)', () => {
  it('renders IssueToggleList in deferred mode inside the Edit dialog', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const user = await openEditDialog()
    const toggle = await screen.findByRole('button', { name: 'Toggle issue #6' })
    expect(toggle).toBeInTheDocument()
    // Deferred mode: toggling queues locally and sends nothing until Save.
    await user.click(toggle)
    expect(transport.calls('POST /api/v2/issues/1/read-markers')).toEqual([])
  })

  it('flushes pending issue mutations before saving the thread', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const user = await openEditDialog()
    await user.click(await screen.findByRole('button', { name: 'Toggle issue #6' }))
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    await waitFor(() => expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1))
    expect(transport.calls('POST /api/v2/issues/1/read-markers')).toHaveLength(1)
    expect(sequenceOf('POST /api/v2/issues/1/read-markers')).toBeLessThan(sequenceOf('PATCH /api/v2/threads/1'))
  })

  it('skips the flush when there are no pending issue mutations', async () => {
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const user = await openEditDialog()
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    await waitFor(() => expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1))
    expect(transport.calls('POST /api/v2/issues/1/read-markers')).toEqual([])
  })

  it('reports a flush failure and skips the thread update', async () => {
    markerResponses.push({ status: 500, data: { detail: 'Flush failed' } })
    const consoleSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    renderPage()
    await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

    const user = await openEditDialog()
    await user.click(await screen.findByRole('button', { name: 'Toggle issue #6' }))
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    await waitFor(() => {
      expect(consoleSpy).toHaveBeenCalledWith(
        'Failed to update thread or flush issues:',
        expect.any(Error),
      )
    })
    expect(transport.calls('PATCH /api/v2/threads/1')).toEqual([])
    consoleSpy.mockRestore()
  })
})
