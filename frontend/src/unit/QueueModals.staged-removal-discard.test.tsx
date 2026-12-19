import { render as rtlRender, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { useState, type ReactElement } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueModals } from '../pages/QueuePage/QueueModals'
import { DEFAULT_CREATE_STATE, type QueueFormState } from '../pages/QueuePage/types'
import { ToastProvider } from '../contexts/ToastContext'
import type { ThreadListItem } from '../types'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

function render(ui: ReactElement) {
  return rtlRender(
    <MemoryRouter>
      <ToastProvider>{ui}</ToastProvider>
    </MemoryRouter>,
  )
}

/**
 * Full-draft regression for #5864 / MQA-QUEUE-008: staging a structural edit in
 * the Queue page Edit Series dialog must make the close control ask before
 * discarding. The structure preview is deliberately left unresolved to cover
 * the window where the staged edit is not yet a queued mutation. Issue removal
 * was retired in #6742, so a staged reorder is the structural edit covered.
 */

// SAFETY: test fixture supplies only the fields QueueModals and IssueToggleList read for this edit draft.
const EDITING_THREAD = {
  id: 99,
  title: 'Detective Comics',
  notes: null,
  issues_remaining: 1,
  total_issues: 4,
  queue_position: 1,
  blocking_reasons: [],
  created_at: '2026-03-08T00:00:00Z',
  is_blocked: false,
  last_activity_at: null,
  status: 'active',
  manual_creator_credits: [],
  tags: [],
} as ThreadListItem

function Harness({ onCloseEdit }: { onCloseEdit: () => void }) {
  const [editForm, setEditForm] = useState<QueueFormState>({ ...DEFAULT_CREATE_STATE, title: 'Detective Comics' })
  return (
    <QueueModals
      openModal="edit"
      createForm={DEFAULT_CREATE_STATE}
      editForm={editForm}
      setCreateForm={vi.fn()}
      setEditForm={setEditForm}
      issuePreview={null}
      issueParseError={null}
      issueParseWarnings={[]}
      issueParseBreakdown={[]}
      editingThread={EDITING_THREAD}
      repositioningThread={null}
      dependencyThread={null}
      threadToMigrate={null}
      showMigrationDialog={false}
      reactivateThreadId=""
      setReactivateThreadId={vi.fn()}
      issuesToAdd={1}
      setIssuesToAdd={vi.fn()}
      activeThreads={[]}
      completedThreads={[]}
      queueSize={1}
      onCreateSubmit={vi.fn(async () => undefined)}
      onEditSubmit={vi.fn(async () => undefined)}
      onReactivateSubmit={vi.fn(async () => undefined)}
      onRepositionConfirm={vi.fn()}
      onDependencyChanged={vi.fn(async () => undefined)}
      onCloseCreate={vi.fn()}
      onCloseEdit={onCloseEdit}
      onCloseReactivate={vi.fn()}
      onCloseReposition={vi.fn()}
      onCloseDependency={vi.fn()}
      onMigrationComplete={vi.fn(async () => undefined)}
      onMigrationSkip={vi.fn()}
      onCloseMigration={vi.fn()}
      onOpenMigrationDialog={vi.fn()}
      isPendingCreate={false}
      isPendingEdit={false}
      isPendingReactivate={false}
      showRollNudge={false}
      onDismissRollNudge={vi.fn()}
      onRollNudgeNavigate={vi.fn()}
    />
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  transport = installReadingListTransport({
    'GET /api/v2/threads/99/issues': () => ({
      data: {
        issues: [
          { id: 2, thread_id: 99, issue_number: '4', status: 'unread', read_at: null, created_at: 'now' },
          { id: 3, thread_id: 99, issue_number: '5', status: 'unread', read_at: null, created_at: 'now' },
        ],
        total_count: 2, page_size: 100, next_page_token: null,
      },
    }),
    // Leave the preview in flight: the reader staged the reorder but has not
    // confirmed the projected before/after rows yet.
    'POST /api/v2/threads/99/issues/structure-preview': () => new Promise(() => undefined),
    'PUT /api/v2/threads/99/issue-order': () => ({ data: {} }),
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
    'GET /api/v2/threads/99/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads/99/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/99/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/99/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/tags/effective/threads/99/issues': () => ({ data: { thread_id: 99, issues: [] } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('Queue Edit Series staged reorder discard (#5864)', () => {
  it('asks before discarding a draft whose only change is a staged reorder', async () => {
    const user = userEvent.setup()
    const close = vi.fn()
    render(<Harness onCloseEdit={close} />)
    await waitFor(() => expect(screen.getByTestId('issue-pill-2')).toBeInTheDocument())

    await user.click(screen.getByTestId('issue-reorder-toggle'))
    await user.click(screen.getByTestId('issue-move-down-2'))

    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    const prompt = await screen.findByRole('dialog', { name: 'Discard changes?' })
    expect(prompt).toBeInTheDocument()
    expect(close).not.toHaveBeenCalled()

    await user.click(within(prompt).getByRole('button', { name: 'Keep editing' }))
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument()
    expect(close).not.toHaveBeenCalled()
  })

  it('discards only after confirmation and never saves the reorder on close', async () => {
    const user = userEvent.setup()
    const close = vi.fn()
    render(<Harness onCloseEdit={close} />)
    await waitFor(() => expect(screen.getByTestId('issue-pill-2')).toBeInTheDocument())

    await user.click(screen.getByTestId('issue-reorder-toggle'))
    await user.click(screen.getByTestId('issue-move-down-2'))
    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    const prompt = await screen.findByRole('dialog', { name: 'Discard changes?' })
    await user.click(within(prompt).getByRole('button', { name: 'Discard changes' }))
    expect(close).toHaveBeenCalledTimes(1)
    expect(transport.calls('PUT /api/v2/threads/99/issue-order')).toEqual([])
  })

  it('closes an unchanged draft without prompting', async () => {
    const user = userEvent.setup()
    const close = vi.fn()
    render(<Harness onCloseEdit={close} />)
    await waitFor(() => expect(screen.getByTestId('issue-pill-2')).toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(screen.queryByRole('dialog', { name: 'Discard changes?' })).not.toBeInTheDocument()
    expect(close).toHaveBeenCalledTimes(1)
  })
})
