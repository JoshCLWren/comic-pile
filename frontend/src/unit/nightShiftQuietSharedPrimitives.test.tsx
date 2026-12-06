/**
 * Night Shift A2 shared primitive contracts (#6043).
 *
 * Shared dialogs, the modal close control, History's secondary action and the
 * router links use the canonical quiet/focus roles instead of local filled or
 * outline-free dialects. Destructive confirmations keep danger semantics.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import ConfirmDialog from '../components/ConfirmDialog'
import DeleteIssueDialog from '../pages/QueuePage/DeleteIssueDialog'
import DeleteThreadDialog from '../pages/QueuePage/DeleteThreadDialog'
import RemoveThreadDialog from '../pages/QueuePage/RemoveThreadDialog'
import { HistorySecondaryButton } from '../pages/HistoryFilters'
import type { Issue, ThreadListItem } from '../types'

function readSource(relativePath: string): string {
  return readFileSync(resolve(process.cwd(), relativePath), 'utf8')
}

// SAFETY: the dialog fixtures only read these five ThreadListItem fields, so the literal satisfies the full type.
const thread = {
  id: 1,
  title: 'Saga',
  status: 'active',
  queue_position: 1,
  issues_remaining: 1,
} as ThreadListItem

describe('quiet shared dialogs (#6043)', () => {
  it('keeps ConfirmDialog cancel quiet while the destructive confirm stays danger', () => {
    render(
      <ConfirmDialog
        isOpen
        title="Delete Reading List"
        confirmLabel="Delete"
        isPending={false}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      >
        <p>This cannot be undone.</p>
      </ConfirmDialog>,
    )

    const cancel = screen.getByRole('button', { name: 'Cancel' })
    expect(cancel.className).toContain('action-quiet')
    expect(cancel.className).not.toContain('theme-danger')

    const confirm = screen.getByRole('button', { name: 'Delete' })
    expect(confirm.className).toContain('bg-[var(--theme-danger)]')
    expect(confirm.className).not.toContain('action-quiet')
  })

  it('gives the shared Modal close control a visible focus ring', () => {
    render(
      <ConfirmDialog
        isOpen
        title="Delete Reading List"
        confirmLabel="Delete"
        isPending={false}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      >
        <p>This cannot be undone.</p>
      </ConfirmDialog>,
    )

    const close = screen.getByRole('button', { name: 'Close modal' })
    expect(close.className).toContain('focus-visible:ring-2')
    expect(close.className).toContain('focus-visible:ring-[var(--theme-focus-ring)]')
  })

  it('uses the shared quiet role for the Delete Series cancel', () => {
    render(
      <DeleteThreadDialog
        thread={thread}
        isPending={false}
        error={null}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )

    const cancel = screen.getByRole('button', { name: 'Cancel' })
    expect(cancel.className).toContain('action-quiet')
    expect(cancel.className).not.toContain('theme-danger')
    expect(screen.getByTestId('confirm-delete-thread').className).toContain(
      'bg-[var(--theme-danger)]',
    )
  })

  it('uses the shared quiet role for Remove from Queue and Delete Issue cancels', () => {
    const { unmount } = render(
      <RemoveThreadDialog
        thread={thread}
        isPending={false}
        error={null}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )
    expect(screen.getByRole('button', { name: 'Cancel' }).className).toContain('action-quiet')
    unmount()

    // SAFETY: DeleteIssueDialog reads only the id and issue_number fields in this render, so the partial literal is safe.
    render(
      <DeleteIssueDialog
        issue={{ id: 1, issue_number: '1' } as Issue}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    )
    expect(screen.getByRole('button', { name: 'Cancel' }).className).toContain('action-quiet')
  })
})

describe('quiet secondary controls outside dialogs (#6043)', () => {
  it('builds History recovery/reset actions on the shared quiet role', () => {
    render(
      <HistorySecondaryButton onClick={vi.fn()} disabled>
        Clear filters
      </HistorySecondaryButton>,
    )

    const button = screen.getByRole('button', { name: 'Clear filters' })
    expect(button.className).toContain('action-quiet')
    expect(button).toBeDisabled()
  })

  it('does not reintroduce filled or panel-hover secondary links on Crossover detail', () => {
    const crossover = readSource('src/pages/CrossoverDetailPage.tsx')
    expect(crossover.match(/action-quiet rounded-lg px-4 py-2 text-sm font-medium/g)).toHaveLength(2)
    expect(crossover).not.toContain(
      'bg-[var(--theme-bg-panel)] px-4 py-2 text-sm font-medium text-[var(--theme-text-muted)]',
    )
  })
})
