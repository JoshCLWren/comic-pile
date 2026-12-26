import { render } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { vi } from 'vitest'
import QueueThreadCard from '../pages/QueuePage/QueueThreadCard'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { ToastProvider } from '../contexts/ToastContext'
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
    manual_creator_credits: [],
    tags: [],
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
    isDragOver: false,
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
    defaultExpanded: true,
    ...overrides,
  }
  return {
    props: defaults,
    ...render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })}>
        <MemoryRouter>
          <ToastProvider>
            <PositionMenuProvider>
              <QueueThreadCard {...defaults} />
            </PositionMenuProvider>
          </ToastProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    ),
  }
}
