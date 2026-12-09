import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes, useParams } from 'react-router-dom'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingPlanDetailPage, { availabilityLabel } from '../pages/ReadingPlanDetailPage'
import { continuityPlansApi, type ReadingPlanReaderView } from '../services/api-continuity-plans'
import { cast } from '../utils/cast'

vi.mock('../services/api-continuity-plans', async () => {
  const actual = await vi.importActual<typeof import('../services/api-continuity-plans')>(
    '../services/api-continuity-plans',
  )
  return {
    ...actual,
    continuityPlansApi: {
      ...actual.continuityPlansApi,
      getReader: vi.fn(),
    },
  }
})

vi.mock('../services/api-queue', async () => {
  const actual = await vi.importActual<typeof import('../services/api-queue')>('../services/api-queue')
  return { ...actual, queueApi: { ...actual.queueApi, moveToFront: vi.fn() } }
})

vi.mock('../services/api-tags', () => ({
  tagsApi: {
    threadIssuesEffective: vi.fn().mockResolvedValue({ thread_id: 1, issues: [] }),
    effectiveForPlan: vi.fn(),
    unassign: vi.fn(),
  },
}))

vi.mock('../components/ReadingPlanAddMaterial', () => ({
  default: () => <div data-testid="add-from-cbl">Add from CBL</div>,
}))

vi.mock('../components/Tags/TagSection', () => ({
  TagSection: () => <div data-testid="reading-plan-tags">Tags</div>,
}))

const mockGetReader = vi.mocked(continuityPlansApi.getReader)
const mockMoveToFront = vi.mocked(queueApi.moveToFront)

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

function renderPage(planId = '12') {
  return render(
    <MemoryRouter initialEntries={['/continuity-plans/' + planId]}>
      <Routes>
        <Route path="/continuity-plans/:id" element={<ReadingPlanDetailPage />} />
        <Route path="/continuity-plans/:id/edit" element={<div>Editor</div>} />
        <Route path="/reading-lists/:id" element={<div>Reading List editor {id}</div>} />
        <Route path="/" element={<div>Roll screen</div>} />
      </Routes>
    </MemoryRouter>,
    { wrapper: createWrapper() },
  )
}

const blockedIssue = {
  occurrence_id: 'c75',
  issue_id: 75,
  lane_id: 'main',
  display_position: 1,
  issue_number: '75',
  thread_id: 8,
  thread_title: 'Cable',
  status: 'unread',
  availability: 'blocked' as const,
  blockers: [
    {
      issue_id: 95,
      thread_id: 4,
      thread_title: 'X-Men',
      issue_number: '95',
      explanation: 'Blocked by X-Men: #95',
    },
  ],
  source_paths: ['Marvel/Age of Apocalypse.cbl'],
}

const availableIssue = {
  occurrence_id: 'x95',
  issue_id: 95,
  lane_id: 'main',
  display_position: 0,
  issue_number: '95',
  thread_id: 4,
  thread_title: 'X-Men',
  status: 'unread',
  availability: 'available' as const,
  blockers: [],
  source_paths: ['Marvel/Age of Apocalypse.cbl'],
}

const laterIssue = {
  occurrence_id: 'c76',
  issue_id: 76,
  lane_id: 'main',
  display_position: 2,
  issue_number: '76',
  thread_id: 8,
  thread_title: 'Cable',
  status: 'unread',
  availability: 'later' as const,
  blockers: [],
  source_paths: ['Marvel/Age of Apocalypse.cbl'],
}

const readerView: ReadingPlanReaderView = {
  reading_list_id: null,
  plan_id: 12,
  name: 'Age of Apocalypse',
  ordering_mode: 'informational',
  progress: { total_issues: 3, read_issues: 0 },
  available_now: [availableIssue],
  blocked_next: [blockedIssue],
  lanes: [
    {
      id: 'main',
      name: 'Main',
      order: 0,
      issues: [availableIssue, blockedIssue, laterIssue],
    },
  ],
  sources: [
    {
      id: 1,
      raw_source_path: 'Marvel/Age of Apocalypse.cbl',
      repository: null,
      source_path: null,
      revision_sha: null,
      content_hash: null,
      adopted_at: null,
      recorded_at: '2026-10-12T00:00:00Z',
    },
  ],
  release_sources: [
    {
      source_id: 901,
      thread_id: 4,
      external_identity_id: 77,
      provider_volume_id: '4000-77',
      provider_title: 'X-Men',
      provider_publisher: 'Marvel',
      provider_start_year: 1963,
      provider_issue_count: 12,
      enabled: true,
      last_synced_at: '2026-10-17T05:00:00Z',
    },
  ],
  release_candidates: [
    {
      thread_id: 9,
      thread_title: 'Ultimate Spider-Man',
      mapping_state: 'confirmed',
      external_identity_id: 88,
      provider_volume_id: '60520-1234',
      provider_title: 'Ultimate Spider-Man (2024)',
      provider_publisher: 'Marvel',
      provider_start_year: 2024,
      provider_issue_count: 8,
      mapping_status: 'confirmed',
      enableable: true,
      followed: false,
    },
    {
      thread_id: 10,
      thread_title: 'Unmapped Series',
      mapping_state: 'unmapped',
      external_identity_id: null,
      provider_volume_id: null,
      provider_title: null,
      provider_publisher: null,
      provider_start_year: null,
      mapping_status: null,
      enableable: false,
      followed: false,
    },
  ],
}

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
const patchIssue = vi.spyOn(issueCardsApi, 'patchIssue')
function cardFor(issueId: number): IssueCard {
  const issue = [availableIssue, blockedIssue, laterIssue].find((row) => row.issue_id === issueId) ?? laterIssue
  return { issue_id: issue.issue_id, thread_id: issue.thread_id, thread_title: issue.thread_title,
    issue_number: issue.issue_number, status: 'unread', rating: null,
    mapping_state: 'unmapped', has_confirmed_identity: false }
}
beforeEach(() => {
  vi.clearAllMocks()
  fetchCards.mockImplementation(async (ids) => ids.map(cardFor))
  mockMoveToFront.mockResolvedValue(undefined)
  mockGetReader.mockResolvedValue(readerView)
  mockPlanTags.mockResolvedValue({
    target_type: 'ContinuityPlan',
    target_id: 12,
    direct_tags: [],
    effective_tags: [],
  })
})

describe('ReadingPlanDetailPage', () => {
  // existing tests ...

  it('displays recovery decision as primary action for ambiguous errors and does not show Try again button', async () => {
    // Mock error with ambiguous message
    mockGetReader.mockRejectedValueOnce({
      message: 'Ambiguous Reading List',
    } as any)

    renderPage()

    // Wait for the ambiguous recovery component to appear
    const recoverySection = await screen.findByTestId('ambiguous-plan-recovery')
    expect(recoverySection).toBeInTheDocument()

    // Ensure Try again button is not present
    const tryAgainButton = screen.queryByRole('button', { name: 'Try again' })
    expect(tryAgainButton).not.toBeInTheDocument()

    // Verify source decision text is shown
    expect(screen.getByText('Choose this Plan\'s reading-order source')).toBeInTheDocument()
  })
})