import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { useUpdateThread } from '../hooks/useThread'
import { threadsApi } from '../services/api-threads'
import { dependenciesApi } from '../services/api-dependencies'
import { readingBoundariesApi } from '../services/api-reading-boundaries'
import { issuesApi } from '../services/api-issues'
import { issueCardsApi } from '../services/issueCardsApi'
import { tagsApi } from '../services/api-tags'

const navigateSpy = vi.fn()
const routeParams = { id: '1' }

interface LocationState {
  search?: string
  state?: { openEditModal?: boolean }
}

const locationState: LocationState = { state: undefined }

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual<typeof import('react-router-dom')>('react-router-dom')
  return { ...actual, useNavigate: () => navigateSpy, useParams: () => routeParams, useLocation: () => locationState }
})
vi.mock('../hooks/useThread', async () => {
  const actual = await vi.importActual<typeof import('../hooks/useThread')>('../hooks/useThread')
  return { ...actual, useUpdateThread: vi.fn() }
})
vi.mock('../services/api-threads', () => ({ threadsApi: { get: vi.fn(), update: vi.fn() } }))
vi.mock('../services/api-dependencies', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-dependencies')>()
  return {
    ...actual,
    dependenciesApi: {
      getBatchBlockingInfo: vi.fn().mockResolvedValue({ threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } }),
      getIssueDependencies: vi.fn().mockResolvedValue({ incoming: [], outgoing: [] }),
      getConnectedThreads: vi.fn().mockResolvedValue({ connected_threads: [] }),
    },
  }
})
vi.mock('../services/api-reading-boundaries', () => ({ readingBoundariesApi: { batch: vi.fn() } }))
vi.mock('../services/api-issues', () => ({ issuesApi: { list: vi.fn(), listCreators: vi.fn() } }))
vi.mock('../services/issueCardsApi', () => ({ issueCardsApi: { fetchCards: vi.fn() } }))
vi.mock('../services/api-tags', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn().mockResolvedValue({ tags: [] }),
      effectiveForIssue: vi.fn().mockResolvedValue({ target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [] }),
      effectiveForThread: vi.fn().mockResolvedValue({ target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] }),
      effectiveForPlan: vi.fn().mockResolvedValue({ target_type: 'ContinuityPlan', target_id: 0, direct_tags: [], effective_tags: [] }),
      threadIssuesEffective: vi.fn().mockResolvedValue({ thread_id: 1, issues: [] }),
      bulkAssign: vi.fn(),
      bulkUnassign: vi.fn(),
    },
  }
})

const mockedUseUpdateThread = vi.mocked(useUpdateThread)
const mockedThreadsApiGet = vi.mocked(threadsApi.get)
const mockedReadingBoundaries = vi.mocked(readingBoundariesApi.batch)
const mockedFetchCards = vi.mocked(issueCardsApi.fetchCards)

beforeEach(() => {
  routeParams.id = '1'
  locationState.state = undefined
  locationState.search = undefined
  navigateSpy.mockReset()
  // SAFETY: the hook mock returns only the fields the component under test reads
  mockedUseUpdateThread.mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
  // SAFETY: this partial thread payload carries only the fields ThreadDetailView reads
  mockedThreadsApiGet.mockReset().mockResolvedValue({
    id: 1, title: 'Saga', issues_remaining: 5, queue_position: 1,
    status: 'active', total_issues: null, notes: null,
  } as never)
  vi.mocked(issuesApi.list).mockReset().mockResolvedValue({ issues: [], next_page_token: null, total_count: 0, page_size: 100 })
  vi.mocked(issuesApi.listCreators).mockReset().mockResolvedValue({ thread_id: 1, issues: [] })
  vi.mocked(dependenciesApi.getBatchBlockingInfo).mockReset().mockResolvedValue({ threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } })
  vi.mocked(dependenciesApi.getConnectedThreads).mockReset().mockResolvedValue({ thread_id: 1, connected_threads: [] })
  vi.mocked(tagsApi.threadIssuesEffective).mockReset().mockResolvedValue({ thread_id: 1, issues: [] })
  mockedReadingBoundaries.mockReset()
  mockedFetchCards.mockReset().mockResolvedValue([])
})

function renderPage() {
  return render(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )
}

const defaultWaitingIssue: BoundaryIssue = {
  issue_id: 90,
  thread_id: 2,
  issue_number: '2',
  thread_title: 'Other',
  label: 'Other #2',
  reading_lists: [],
}

function blockedBoundary(
  reason: string,
  waitingOn: readonly BoundaryIssue[] = [defaultWaitingIssue],
): Awaited<ReturnType<typeof readingBoundariesApi.batch>> {
  return {
    evaluator: 'enabled',
    threads: {
      1: {
        thread_id: 1,
        state: 'blocked',
        summary: 'Blocked',
        next: {
          issue: {
            issue_id: 56,
            thread_id: 1,
            issue_number: '105',
            thread_title: 'Saga',
            label: 'Saga #105',
            reading_lists: [],
          },
        },
        blockers: [{ kind: 'strict_order', origin: 'reading_list', reason, waiting_on: [...waitingOn] }],
      },
    },
  }
}

describe('ThreadDetailView recovery links (#6158)', () => {
  it.each([
    { name: 'review-reading-order', boundary: blockedBoundary('Strict order in Julix: waiting on Other #2', [{ issue_id: 90, thread_id: 2, issue_number: '2', thread_title: 'Other', label: 'Other #2', reading_lists: [{ list_id: 12, name: 'Julix', mode: 'strict' }] }]), card: undefined, testId: 'recovery-review-reading-order', href: '/reading-lists/12', label: 'Review reading order' },
    { name: 'edit-blocked-prerequisite', boundary: blockedBoundary('Reader prerequisite: waiting on Other #55'), card: undefined, testId: 'recovery-edit-blocked-prerequisite', href: '/thread/2?prerequisites=1', label: 'Edit blocked prerequisite' },
    { name: 'map-exact-issue', boundary: blockedBoundary('Identity mapping is not confirmed'), card: { issue_id: 56, mapping_state: 'unmapped', has_confirmed_identity: false }, testId: 'recovery-map-exact-issue', href: '/thread/1?issue=56#issue-56', label: 'Map exact issue' },
    { name: 'fix-number-alias', boundary: blockedBoundary('Fix number alias for this issue'), card: { issue_id: 56, mapping_state: 'confirmed', has_confirmed_identity: true, issue_number_alias: '109', provider_issue_number: '109' }, testId: 'recovery-fix-number-alias', href: '/thread/1?issue=56#issue-56', label: 'Fix number alias' },
    { name: 'resolve-duplicate', boundary: blockedBoundary('Potential duplicate issue detected'), card: undefined, testId: 'recovery-resolve-duplicate', href: '/duplicate-reconciliation', label: 'Resolve duplicate' },
    { name: 'undo-bulk-action', boundary: blockedBoundary('Undo last bulk action'), card: undefined, testId: 'recovery-undo-bulk-action', href: '/history', label: 'Undo last bulk action' },
  ])('renders $name link in next-issue availability panel', async ({ boundary, card, testId, href, label }) => {
    const user = userEvent.setup()
    // SAFETY: partial boundary payload shaped for this test
    mockedReadingBoundaries.mockResolvedValue(boundary as never)
    if (card) {
      // SAFETY: partial card payload shaped for this test
      mockedFetchCards.mockResolvedValue([card] as never)
    }
    renderPage()

    const link = await screen.findByTestId(testId)
    expect(link).toHaveTextContent(label)
    expect(link).toHaveAttribute('href', href)
    expect(link).toHaveClass('min-h-11')

    link.focus()
    expect(link).toHaveFocus()
    await user.keyboard('{Enter}')

    const panel = screen.getByLabelText('Next issue availability')
    panel.style.width = '390px'
    expect(link).toBeVisible()
  })

  it('renders no links for unknown reasons', async () => {
    // SAFETY: partial boundary payload shaped for this test
    mockedReadingBoundaries.mockResolvedValue(blockedBoundary('Something unrelated') as never)
    renderPage()

    await screen.findByLabelText('Next issue availability')
    // wait for boundary to render
    await waitFor(() => expect(mockedReadingBoundaries).toHaveBeenCalled())
    expect(screen.queryByTestId('recovery-review-reading-order')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-edit-blocked-prerequisite')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-map-exact-issue')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-fix-number-alias')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-resolve-duplicate')).not.toBeInTheDocument()
    expect(screen.queryByTestId('recovery-undo-bulk-action')).not.toBeInTheDocument()
  })
})
