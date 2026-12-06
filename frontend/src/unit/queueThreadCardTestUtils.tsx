import { render } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { vi } from 'vitest'
import QueueThreadCard from '../pages/QueuePage/QueueThreadCard'
import type { BlockingDependency, ThreadListItem } from '../types'

export function createMockThread(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return {
    id: 1,
    title: 'Test Thread',
    issues_remaining: 5,
    total_issues: 10,
    next_unread_issue_number: null,
    queue_position: 1,
    status: 'active',
    is_blocked: false,
    blocking_reasons: [],
    notes: null,
    last_activity_at: null,
    created_at: '2024-01-01T00:00:00.000Z',
    comicvine_mapping: null,
    ...overrides,
  }
}

export function renderCard(
  thread: ThreadListItem,
  overrides: Partial<Parameters<typeof QueueThreadCard>[0]> = {},
) {
  const defaults = {
    thread,
    index: 0,
    isBlocked: false,
    // SAFETY: this fixture declares no blocking dependencies
    blockingDependencies: [] as BlockingDependency[],
    // SAFETY: empty literal satisfies the DependencyGroupSummary subset this card renders.
    crossoverGroups: [] as { id: number; name: string }[],
    crossoverGroupsLoading: false,
    crossoverGroupsError: false,
    isDragOver: false,
    snoozeIcon: '',
    snoozeLabel: '',
    snoozeDisabled: false,
    onCardClick: vi.fn(),
    onDragStart: vi.fn(),
    onDragEnd: vi.fn(),
    onDragOver: vi.fn(),
    onDrop: vi.fn(),
    onSnooze: vi.fn(),
    onMoveToFront: vi.fn(),
    onMoveToBack: vi.fn(),
    onReposition: vi.fn(),
    onEdit: vi.fn(),
    onDependencies: vi.fn(),
    onDelete: vi.fn(),
    ...overrides,
  }
  return {
    props: defaults,
    ...render(
      <MemoryRouter>
        <QueueThreadCard {...defaults} />
      </MemoryRouter>,
    ),
  }
}
