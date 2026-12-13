import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { screen, waitFor } from '@testing-library/react'
import type { ThreadListItem } from '../types'
import { comicVineApi } from '../services/api-comicvine'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'

vi.mock('../components/Tooltip', () => ({
  default: ({ children, content }: { children: React.ReactNode; content?: string }) => (
    <div data-testid="mock-tooltip" data-content={content}>{children}</div>
  ),
}))

vi.mock('../pages/QueuePage/QueueNextIssueCard', () => ({
  default: ({ threadId }: { threadId: number }) => (
    <div data-testid="mock-queue-next-issue">Canonical issue lookup for {threadId}</div>
  ),
}))

vi.mock('../components/ComicIssueMappingAction', () => ({
  default: ({ issueId, issueNumber }: { issueId: number; issueNumber: string }) => (
    <button type="button" data-testid={`mock-map-issue-${issueId}`}>
      Map #{issueNumber}
    </button>
  ),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    refreshMetadata: vi.fn().mockResolvedValue({ outcome: 'complete' }),
  },
}))

vi.mock('../components/MarqueeTitle', () => ({
  MarqueeTitle: ({ title }: { title: string }) => <span data-testid="mock-marquee">{title}</span>,
}))

vi.mock('../components/PositionMenu', () => ({
  default: ({
    onDependencies,
    onMoveToFront,
    onMoveToBack,
    onEdit,
    onSnooze,
    snoozeLabel,
    snoozeDisabled,
  }: {
    onDependencies: () => void
    onMoveToFront: () => void
    onMoveToBack: () => void
    onEdit: () => void
    onSnooze?: (thread: ThreadListItem) => void
    snoozeLabel?: string
    snoozeDisabled?: boolean
  }) => (
    <div data-testid="mock-position-menu">
      <button type="button" data-testid="mock-position-move-to-front" onClick={onMoveToFront}>
        Move to Front
      </button>
      <button type="button" data-testid="mock-position-move-to-back" onClick={onMoveToBack}>
        Move to Back
      </button>
      <button type="button" data-testid="mock-position-edit" onClick={onEdit}>
        Edit
      </button>
      {snoozeLabel && (
        <button
          type="button"
          data-testid="mock-position-snooze"
          // SAFETY: the card forwards the thread to onSnooze without reading its fields
          onClick={onSnooze ? () => onSnooze({} as ThreadListItem) : undefined}
          disabled={snoozeDisabled}
        >
          {snoozeLabel}
        </button>
      )}
      <button type="button" data-testid="mock-position-dependencies" onClick={onDependencies}>
        Dependencies
      </button>
    </div>
  ),
}))

vi.mock('../components/QueueMapSeriesDialog', () => ({
  default: (_props: {
    isOpen: boolean
    threadTitle: string
    onClose: () => void
    onMapped: (ids: number[]) => void
  }) => null,
}))

describe('QueueThreadCard maintenance rows', () => {
  it('shows the truthful maintenance count and direct rows without opening Thread', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    const thread = createMockThread({
      title: 'Stormwatch Vol. 1',
      maintenance: {
        unmapped_issue_count: 1,
        mapped_missing_cover_count: 1,
        missing_cover_issue_count: 2,
        affected_issue_count: 2,
        affected_issues: [
          {
            issue_id: 41,
            issue_number: '3',
            status: 'read',
            has_confirmed_identity: false,
            cover_image_url: null,
          },
          {
            issue_id: 42,
            issue_number: '4',
            status: 'unread',
            has_confirmed_identity: true,
            cover_image_url: null,
          },
        ],
        affected_issue_limit_reached: false,
      },
    })
    renderCard(thread, { onCardClick })

    const toggle = screen.getByRole('button', { name: 'Show 2 matching comics' })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await user.click(toggle)

    expect(onCardClick).not.toHaveBeenCalled()
    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent(
      '2 matching issues',
    )
    expect(screen.getByText('Mapped, but no usable cover is stored')).toBeInTheDocument()
    expect(screen.getByText('Not mapped to ComicVine yet')).toBeInTheDocument()
    expect(screen.getByTestId('mock-map-issue-41')).toHaveTextContent('Map #3')
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })

  it('stops offering a retry once the provider confirms it has no usable cover', async () => {
    const user = userEvent.setup()
    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValueOnce({
      issue_id: 42,
      refreshed: true,
      comicvine_issue_id: '12345',
      outcome: 'complete',
      retry_after_seconds: null,
    })
    const thread = createMockThread({
      title: 'Stormwatch Vol. 1',
      maintenance: {
        unmapped_issue_count: 0,
        mapped_missing_cover_count: 1,
        missing_cover_issue_count: 1,
        affected_issue_count: 1,
        affected_issues: [
          {
            issue_id: 42,
            issue_number: '4',
            status: 'unread',
            has_confirmed_identity: true,
            cover_image_url: null,
          },
        ],
        affected_issue_limit_reached: false,
      },
    })
    renderCard(thread, { onCardClick: vi.fn() })

    await user.click(screen.getByRole('button', { name: 'Show 1 matching comic' }))
    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Retry cover' })).not.toBeInTheDocument(),
    )
    expect(screen.getByText(/provider has no usable cover/)).toBeInTheDocument()
  })

  it('shows the upcoming date separately from missing mapping', () => {
    const thread = createMockThread({
      title: 'Absolute Batman: Beyond Ark M',
      upcoming: {
        issue_count: 1,
        next_on_sale_date: '2026-12-16',
        issues: [{ issue_id: 7, issue_number: '1', on_sale_date: '2026-12-16' }],
        issue_limit_reached: false,
      },
    })
    renderCard(thread)

    expect(screen.getByTestId('queue-upcoming-summary')).toBeInTheDocument()
    expect(screen.getByText('next Dec 16')).toBeVisible()
    expect(screen.getByText('1 upcoming issue')).toBeVisible()
    // Mapping absence keeps its own independent indicator.
    expect(screen.getByTestId('series-unmapped')).toBeVisible()
  })
})
