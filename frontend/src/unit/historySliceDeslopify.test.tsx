/**
 * Slice #6371 (parent #6366): history, search and stat views keep the documented
 * typography roles instead of reusing the eyebrow motif as generic decoration.
 *
 * The eyebrow treatment is a deliberate Comic Pile motif for compact
 * status/category labels, so this file asserts that section headers, ordinary
 * metadata and action text no longer borrow it, while the real personal-rating
 * status chip keeps its compact badge treatment.
 */
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import ActivityTimeline from '../pages/history/ActivityTimeline'
import SearchPage from '../pages/SearchPage'
import type { ActivityItem } from '../services/api-activity'

const mocks = vi.hoisted(() => ({
  listThreads: vi.fn(),
  listCompleted: vi.fn(),
  listCBLs: vi.fn(),
  getCreators: vi.fn(),
}))

vi.mock('../services/api-threads', () => ({
  threadsApi: { list: mocks.listThreads, listCompleted: mocks.listCompleted },
}))
vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: { list: mocks.listCBLs },
}))
vi.mock('../services/api-creators', () => ({
  creatorsApi: { getList: mocks.getCreators },
}))
vi.mock('../utils/creatorKey', () => ({
  creatorRoutePath: (key: string) => `/creators/${encodeURIComponent(key)}`,
  parseCreatorKey: (key: string) => (key.startsWith('creator:') ? { kind: 'creator', id: key } : null),
}))
vi.mock('../hooks/useDebounce', () => ({
  useDebounce: <T,>(value: T) => value,
}))

/** Decoration that only a real status or category badge may still carry. */
const EYEBROW_DECORATION = /uppercase|tracking-|text-\[10px\]|font-mono/

function activityItem(
  overrides: Partial<ActivityItem> & Pick<ActivityItem, 'event_id' | 'type' | 'timestamp'>,
): ActivityItem {
  return {
    die_before: null,
    die_after: null,
    rating: null,
    issue_id: null,
    thread_id: null,
    thread_title: null,
    issue_number: null,
    ...overrides,
  }
}

// One calendar day keeps a single group heading; both rows exercise the link and
// button actions that previously used the eyebrow treatment.
const ACTIVITY: ActivityItem[] = [
  activityItem({
    event_id: 1,
    type: 'roll',
    timestamp: '2026-11-08T15:42:35Z',
    thread_id: 3153,
    thread_title: 'Saga',
    issue_number: '4',
    session_id: 900,
    die_before: 4,
    die_after: 6,
  }),
  activityItem({
    event_id: 2,
    type: 'rate',
    timestamp: '2026-11-08T16:42:35Z',
    thread_id: 3153,
    thread_title: 'Saga',
    issue_number: '4',
    rating: 4.5,
  }),
]

function renderTimeline() {
  return render(
    <MemoryRouter>
      <ActivityTimeline
        activity={ACTIVITY}
        cardsByIssue={new Map()}
        restoringThreadId={null}
        onRestoreUnread={() => {}}
      />
    </MemoryRouter>,
  )
}

function elementsWithEyebrowDecoration(container: HTMLElement): string[] {
  return Array.from(container.querySelectorAll<HTMLElement>('*'))
    .filter((element) => EYEBROW_DECORATION.test(element.className))
    .map((element) => `${element.tagName.toLowerCase()}.${element.className}`)
}

describe('history timeline keeps typography roles for non-status text (#6371)', () => {
  it('renders the date group heading as an ordinary section heading', () => {
    renderTimeline()

    const heading = screen.getByRole('heading', { level: 2, name: /November 8, 2026/ })
    expect(heading.className).not.toMatch(EYEBROW_DECORATION)
    expect(heading.className).toMatch(/text-sm font-bold text-\[var\(--theme-text-primary\)\]/)
  })

  it('renders event metadata, links and actions without the eyebrow treatment', () => {
    renderTimeline()

    expect(elementsWithEyebrowDecoration(document.body)).toEqual([])

    const sessionLink = screen.getByRole('link', { name: 'Session' })
    expect(sessionLink.className).toMatch(/text-xs font-medium/)
    expect(sessionLink.className).not.toMatch(EYEBROW_DECORATION)

    for (const seriesLink of screen.getAllByRole('link', { name: 'Open series' })) {
      expect(seriesLink.className).toMatch(/text-xs font-medium/)
      expect(seriesLink.className).not.toMatch(EYEBROW_DECORATION)
    }

    for (const restore of screen.getAllByRole('button', { name: 'Restore unread' })) {
      expect(restore.className).toMatch(/rounded-md px-2 py-1 text-sm font-medium/)
      expect(restore.className).not.toMatch(EYEBROW_DECORATION)
    }
  })

  it('keeps the personal rating as a compact status chip with a plain value', () => {
    renderTimeline()

    const chip = screen.getByLabelText('Your rating 4.5 out of 5')
    expect(chip.className).toMatch(/rounded-full/)
    expect(chip.className).toMatch(/text-\[var\(--theme-personal-accent\)\]/)
    expect(chip.getAttribute('style')).toBeNull()
    expect(chip).toHaveTextContent('4.5 / 5')
    expect(chip.textContent).not.toMatch(/[^\x20-\x7E]/)
  })
})

describe('search keeps typography roles for non-status text (#6371)', () => {
  it('leads the page with its heading and keeps result labels as ordinary text', async () => {
    mocks.listThreads.mockResolvedValue({
      threads: [{ id: 1, title: 'Saga', total_issues: 10 }],
      total: 1,
      next_page_token: null,
    })
    mocks.listCompleted.mockResolvedValue({ threads: [], total: 0, next_page_token: null })
    mocks.listCBLs.mockResolvedValue([])
    mocks.getCreators.mockResolvedValue({ items: [], total: 0 })

    const user = userEvent.setup()
    render(
      <MemoryRouter>
        <SearchPage />
      </MemoryRouter>,
    )

    await user.type(screen.getByLabelText(/Search your collection/i), 'Saga')

    expect(screen.getByRole('heading', { level: 1, name: 'Search' })).toBeInTheDocument()
    expect(screen.getByText('Explore').className).not.toMatch(EYEBROW_DECORATION)

    for (const label of ['Comics & series', 'Reading Lists', 'Creators', 'Active']) {
      for (const element of screen.getAllByText(label)) {
        expect(element.className).not.toMatch(EYEBROW_DECORATION)
      }
    }
  })
})