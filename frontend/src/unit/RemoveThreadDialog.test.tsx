import { cleanup, render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RemoveThreadDialog from '../pages/QueuePage/RemoveThreadDialog'
import type { ThreadListItem } from '../types'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({})
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

function makeThread(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return {
    id: 1,
    title: 'Saga',
    status: 'active',
    queue_position: 1,
    issues_remaining: 1,
    total_issues: null,
    is_blocked: false,
    blocking_reasons: [],
    last_activity_at: null,
    notes: null,
    manual_creator_credits: [],
    tags: [],
    created_at: '2024-01-01T00:00:00Z',
    ...overrides,
  }
}

describe('RemoveThreadDialog', () => {
  const onConfirm = vi.fn()
  const onCancel = vi.fn()

  it('renders nothing when no series is pending removal', () => {
    render(
      <RemoveThreadDialog
        thread={null}
        isPending={false}
        error={null}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    )
    expect(screen.queryByText('Remove from My Comics')).not.toBeInTheDocument()
  })

  it('separates queue-only removal from permanent deletion', () => {
    render(
      <RemoveThreadDialog
        thread={makeThread()}
        isPending={false}
        error={null}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    )

    expect(screen.getByRole('heading', { name: 'Remove from My Comics' })).toBeInTheDocument()
    expect(screen.getByText(/no longer appear in My Comics or rolls/i)).toBeInTheDocument()
    expect(screen.getByText(/kept everything|keeps everything/i)).toBeInTheDocument()
    expect(screen.getByText(/restore it later/i)).toBeInTheDocument()
    // Delete Series is retired (#6742), so the dialog no longer points to it.
    expect(screen.queryByText(/Delete Series/)).not.toBeInTheDocument()
  })

  it('wires the confirm and cancel actions', async () => {
    const user = userEvent.setup()
    render(
      <RemoveThreadDialog
        thread={makeThread()}
        isPending={false}
        error={null}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Remove from My Comics' }))
    expect(onConfirm).toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: /cancel/i }))
    expect(onCancel).toHaveBeenCalled()
  })

  it('labels the confirm action with the pending state and blocks both buttons', () => {
    render(
      <RemoveThreadDialog
        thread={makeThread()}
        isPending={true}
        error={null}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    )
    expect(screen.getByRole('button', { name: 'Removing...' })).toBeDisabled()
    expect(screen.getByRole('button', { name: /cancel/i })).toBeDisabled()
  })

  it('surfaces a removal error as an actionable inline alert', () => {
    render(
      <RemoveThreadDialog
        thread={makeThread()}
        isPending={false}
        error="Thread 1 is not active and cannot be excluded"
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    )
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Thread 1 is not active and cannot be excluded',
    )
  })
})
