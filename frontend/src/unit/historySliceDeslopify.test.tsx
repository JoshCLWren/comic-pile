/**
 * Issue #6371 regression coverage: the history/crossover/stats slice keeps
 * the eyebrow motif for real status markers and non-status text in ordinary
 * documented roles. Non-status eyebrow decoration must never come back.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import ActivityTimeline from '../pages/history/ActivityTimeline'
import type { ActivityItem } from '../services/api-activity'
import { issueCardsApi } from '../services/issueCardsApi'
import SearchPage from '../pages/SearchPage'
import CrossoverDetailPage from '../pages/CrossoverDetailPage'
import {
  dependencyGroupsApi,
  type DependencyGroupDetail,
  type DependencyGroupDetailMember,
} from '../services/api-dependency-groups'
import type { Thread } from '../types'

const listMock = vi.hoisted(() => ({
  listThreads: vi.fn(),
  listCompleted: vi.fn(),
  listCBLs: vi.fn(),
  getCreators: vi.fn(),
}))

vi.mock('../services/api-threads', () => ({
  threadsApi: { list: listMock.listThreads, listCompleted: listMock.listCompleted, get: vi.fn() },
}))
vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: { list: listMock.listCBLs },
}))
vi.mock('../services/api-creators', () => ({
  creatorsApi: { getList: listMock.getCreators },
}))
vi.mock('../services/api-dependency-groups', () => ({
  dependencyGroupsApi: { get: vi.fn(), listForThread: vi.fn(), plansForGroup: vi.fn() },
}))
vi.mock('../services/api', () => ({ threadsApi: { get: vi.fn() } }))
vi.mock('../components/ContainerQueueActions', () => ({ default: () => null }))
vi.mock('../hooks/useDebounce', () => ({ useDebounce: <T,>(value: T) => value }))

function timelineItem(overrides: Partial<ActivityItem>): ActivityItem {
  return {
    event_id: 1,
    type: 'roll',
    timestamp: '2026-11-08T15:42:35.028000Z',
    die_before: null,
    die_after: null,
    rating: null,
    issue_id: null,
    thread_id: null,
    thread_title: null,
    issue_number: null,
    session_id: null,
    ...overrides,
  }
}

const timelineItems: ActivityItem[] = [
  timelineItem({
    event_id: 1,
    type: 'roll',
    die_before: 4,
    die_after: 6,
    thread_id: 3153,
    thread_title: 'Saga',
    issue_number: '4',
    session_id: 77,
  }),
  timelineItem({
    event_id: 2,
    type: 'rate',
    timestamp: '2026-11-08T15:46:25.515000Z',
    rating: 4.5,
    thread_id: 3153,
    thread_title: 'Saga',
    issue_number: '4',
  }),
]

function renderTimeline() {
  return render(<MemoryRouter><ActivityTimeline activity={timelineItems} cardsByIssue={new Map()} restoringThreadId={null} onRestoreUnread={vi.fn()} /></MemoryRouter>)
}

describe('history slice deslopify regression (#6371)', () => {
  it('keeps timeline non-status text in ordinary roles, not eyebrow decoration', () => {
    renderTimeline()

    const heading = screen.getByRole('heading', { level: 2, name: 'November 8, 2026' })
    expect(heading.className).not.toMatch(/uppercase|tracking-|font-mono/)

    const eventType = screen.getByText('roll')
    expect(eventType.className).not.toMatch(/uppercase|tracking-|font-mono/)

    const progression = screen.getByText('Die d4 → d6')
    expect(progression.className).not.toMatch(/uppercase|tracking-|font-mono/)

    const session = screen.getByRole('link', { name: 'Session' })
    expect(session.className).not.toMatch(/uppercase|tracking-|font-mono/)

    for (const link of screen.getAllByRole('link', { name: 'Open series' })) {
      expect(link.className).not.toMatch(/uppercase|tracking-|font-mono/)
    }

    for (const button of screen.getAllByRole('button', { name: 'Restore unread' })) {
      expect(button.className).not.toMatch(/uppercase|tracking-|font-mono/)
    }
  })

  it('keeps the personal-rating chip as a compact badge with plain value text', () => {
    renderTimeline()

    const chip = screen.getByLabelText('Your rating 4.5 out of 5')
    expect(chip.textContent?.trim()).toBe('4.5 / 5')
    expect(chip.textContent).not.toContain('★')
    expect(chip.className).toMatch(/rounded-full/)
    expect(chip.className).toMatch(/text-\[var\(--theme-personal-accent\)\]/)
    expect(chip.getAttribute('style') ?? '').not.toContain('color')
  })

  it('keeps the search page heading and section headers in ordinary roles', async () => {
    listMock.listThreads.mockResolvedValue({ threads: [], total: 0, next_page_token: null })
    listMock.listCompleted.mockResolvedValue({ threads: [], total: 0, next_page_token: null })
    listMock.listCBLs.mockResolvedValue([])
    listMock.getCreators.mockResolvedValue({ items: [], total: 0 })

    render(<MemoryRouter><SearchPage /></MemoryRouter>)

    expect(screen.getByText('Explore').className).not.toMatch(/uppercase|tracking-|font-mono/)
    expect(screen.getByRole('heading', { level: 1, name: 'Search' }).className).not.toMatch(/font-black|uppercase|tracking-/)

    fireEvent.change(screen.getByLabelText(/Search your collection/i), { target: { value: 'Saga' } })
    for (const title of ['Comics & series', 'Reading Lists', 'Creators']) {
      const header = await screen.findByRole('heading', { level: 2, name: title })
      expect(header.className).not.toMatch(/uppercase|tracking-|font-mono/)
    }
  })

  it('keeps the crossover position marker in the application typeface', async () => {
    function makeThread(id: number, title: string): Thread {
      return {
        id,
        title,
        issues_remaining: 1,
        total_issues: 6,
        next_unread_issue_id: null,
        next_unread_issue_number: null,
        queue_position: 1,
        status: 'active',
        is_blocked: false,
        blocking_reasons: [],
        last_activity_at: null,
        last_rating: null,
        notes: null,
        is_test: false,
        created_at: '2026-08-01T00:00:00Z',
      }
    }
    const thread = makeThread(22, 'Nova: Origin')
    // SAFETY: a thread membership carries no issue; the page renders the marker numbered from the membership's sequence_order.
    const member: DependencyGroupDetailMember = {
      membership: {
        id: 1,
        thread_id: thread.id,
        issue_id: null,
        series_title: thread.title,
        issue_number: null,
        sequence_order: 1,
      },
      thread,
      issue: null,
      other_crossovers: [],
    }
    const detail: DependencyGroupDetail = {
      id: 7,
      name: 'Annihilation',
      created_at: '2026-08-01T00:00:00Z',
      memberships: [member],
      linked_plans: [],
    }
    vi.mocked(dependencyGroupsApi.get).mockResolvedValue(detail)
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

    render(
      <MemoryRouter initialEntries={['/crossovers/7']}>
        <Routes>
          <Route path="/crossovers/:group" element={<CrossoverDetailPage />} />
          <Route path="/thread/:id" element={<div>Thread page</div>} />
          <Route path="/continuity-plans/:id" element={<div>Plan page</div>} />
        </Routes>
      </MemoryRouter>,
    )

    const rows = await screen.findAllByTestId('crossover-member-row')
    const marker = rows[0].querySelector('.w-8')
    // SAFETY: the position marker span is the first of the row's children, and the row rendered by this assertion is the member-1 row.
    expect(marker).not.toBeNull()
    expect(marker!.className).not.toMatch(/font-mono/)
  })
})
