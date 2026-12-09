import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ReadingOrderGroups } from '../pages/RollPage/components/ReadingOrderGroups'
import { useDependencyGroups } from '../hooks/useDependencyGroups'
import {
  readRollPendingSelection,
  useRollPendingSelection,
  type RollPendingSelection,
} from '../state/rollPendingSelection'
import { dependenciesApi } from '../services/api-dependencies'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import { issueCardsApi } from '../services/issueCardsApi'
import { isAmbiguousNetworkFailure } from '../hooks/rollMutationReconciliation'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'

vi.mock('../hooks/useDependencyGroups', () => ({
  useDependencyGroups: vi.fn(),
}))
vi.mock('../state/rollPendingSelection', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../state/rollPendingSelection')>()
  return { ...actual, useRollPendingSelection: vi.fn() }
})
vi.mock('../services/api-dependencies', () => ({
  dependenciesApi: {
    getIssueDependencies: vi.fn(),
    listBlockedThreadIds: vi.fn(),
  },
}))
vi.mock('../services/rollBootstrapApi', () => ({
  rollBootstrapApi: {
    get: vi.fn(),
    switchPrerequisite: vi.fn(),
  },
}))
vi.mock('../hooks/rollMutationReconciliation', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks/rollMutationReconciliation')>()
  return { ...actual, isAmbiguousNetworkFailure: vi.fn() }
})

const mockedUseDependencyGroups = vi.mocked(useDependencyGroups)
const mockedUseRollPendingSelection = vi.mocked(useRollPendingSelection)
const mockedGetIssueDependencies = vi.mocked(dependenciesApi.getIssueDependencies)
const mockedListBlockedThreadIds = vi.mocked(dependenciesApi.listBlockedThreadIds)
const mockedSwitchPrerequisite = vi.mocked(rollBootstrapApi.switchPrerequisite)
const mockedBootstrapGet = vi.mocked(rollBootstrapApi.get)
const mockedIsAmbiguousNetworkFailure = vi.mocked(isAmbiguousNetworkFailure)
const fetchCardsSpy = vi.spyOn(issueCardsApi, 'fetchCards')

function makePendingSelection(overrides: Partial<RollPendingSelection> = {}): RollPendingSelection {
  return {
    userId: '1',
    threadId: 17,
    issueId: 55,
    title: 'Original Roll',
    result: 4,
    issuesRemaining: 3,
    queuePosition: 1,
    totalIssues: 5,
    readingProgress: '3/5',
    issueNumber: '1',
    issueNumberAlias: null,
    providerIssueNumber: null,
    nextIssueId: 56,
    nextIssueNumber: '2',
    explanation: null,
    ...overrides,
  }
}

function incomingEdge(
  sourceIssueId: number,
  sourceThreadId: number,
  sourceThreadTitle: string,
  sourceIssueNumber: string,
) {
  return {
    dependency_id: sourceIssueId,
    source_issue_id: sourceIssueId,
    source_issue_number: sourceIssueNumber,
    source_thread_id: sourceThreadId,
    source_thread_title: sourceThreadTitle,
  }
}

function mockUnreadCards(issueIds: number[]): void {
  // SAFETY: test-only IssueCard stub includes the fields this component reads; full generated shape is not needed.
  fetchCardsSpy.mockImplementation(async (ids) => ids.map((issueId) => ({
    issue_id: issueId,
    thread_id: 1000 + issueId,
    thread_title: `Series ${issueId}`,
    issue_number: String(issueId),
    status: issueIds.includes(issueId) ? 'unread' : 'read',
  }) as never))
}

function renderGroups(threadId: number | null) {
  return render(
    <MemoryRouter>
      <ReadingOrderGroups threadId={threadId} />
    </MemoryRouter>,
  )
}

describe('ReadingOrderGroups', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    localStorage.clear()
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedUseRollPendingSelection.mockReturnValue(null)
    mockedGetIssueDependencies.mockResolvedValue({ issue_id: 55, incoming: [], outgoing: [] })
    mockedListBlockedThreadIds.mockResolvedValue([])
    mockedIsAmbiguousNetworkFailure.mockReturnValue(false)
    fetchCardsSpy.mockResolvedValue([])
  })

  it('renders nothing when there is no active thread', () => {
    const { container } = renderGroups(null)

    expect(container).toBeEmptyDOMElement()
    expect(mockedUseDependencyGroups).toHaveBeenCalledWith(null)
  })

  it('announces crossover loading without showing stale names', () => {
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: true, error: null })

    renderGroups(17)

    expect(screen.getByRole('status')).toHaveTextContent('Loading crossovers')
    expect(screen.queryByRole('list')).not.toBeInTheDocument()
  })

  it('renders an accessible crossover error state', () => {
    mockedUseDependencyGroups.mockReturnValue({
      groups: [],
      isLoading: false,
      error: new Error('network failed'),
    })

    renderGroups(17)

    expect(screen.getByRole('alert')).toHaveTextContent('Unable to load crossovers.')
  })

  it('does not add an empty section for threads without crossovers', () => {
    const { container } = renderGroups(17)

    expect(container).toBeEmptyDOMElement()
  })

  it('renders every owned crossover name and preserves long-name wrapping', () => {
    mockedUseDependencyGroups.mockReturnValue({
      groups: [
        { id: 1, name: 'Bwa Haha-era Justice League' },
        { id: 2, name: 'A deliberately long crossover name for narrow mobile screens' },
      ],
      isLoading: false,
      error: null,
    })

    renderGroups(17)

    expect(screen.getByRole('heading', { name: 'Crossover events' })).toBeInTheDocument()
    expect(screen.getByRole('list')).toBeInTheDocument()
    expect(screen.getByText('Bwa Haha-era Justice League')).toBeInTheDocument()
    expect(
      screen.getByText('A deliberately long crossover name for narrow mobile screens'),
    ).toHaveClass('break-words')
  })

  it('renders direct blockers and readable prerequisites from dependency diagnostics with no Bootstrap request', async () => {
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })

    renderGroups(17)

    expect(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i })).toBeInTheDocument()
    expect(screen.getAllByText('Original Roll').length).toBeGreaterThan(0)
    expect(mockedGetIssueDependencies).toHaveBeenCalledWith(55)
    expect(mockedBootstrapGet).not.toHaveBeenCalled()
  })

  it('renders no recovery card for an unblocked pending issue', async () => {
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())

    const { container } = renderGroups(17)

    await waitFor(() => expect(mockedGetIssueDependencies).toHaveBeenCalledWith(55))
    await waitFor(() => expect(container).toBeEmptyDOMElement())
    expect(mockedBootstrapGet).not.toHaveBeenCalled()
  })

  it('renders no recovery card when every incoming prerequisite is already read', async () => {
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    // SAFETY: test-only IssueCard stub includes the fields this component reads; full generated shape is not needed.
    fetchCardsSpy.mockResolvedValue([{
      issue_id: 90,
      thread_id: 9,
      thread_title: 'Earlier Series',
      issue_number: '3',
      status: 'read',
    } as never])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })

    const { container } = renderGroups(17)

    await waitFor(() => expect(mockedGetIssueDependencies).toHaveBeenCalledWith(55))
    await waitFor(() => expect(container).toBeEmptyDOMElement())
  })

  it('marks a prerequisite in a blocked series as not readable without a read action', async () => {
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })
    mockedListBlockedThreadIds.mockResolvedValue([9])

    renderGroups(17)

    expect(await screen.findByText('Blocked')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Earlier Series #3.*Read now/i })).not.toBeInTheDocument()
  })

  it('renders cycle diagnostics instead of presenting a looping chain as complete', async () => {
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90, 55])
    mockedGetIssueDependencies.mockImplementation(async (issueId) => {
      if (issueId === 55) {
        return { issue_id: 55, incoming: [incomingEdge(90, 9, 'Earlier Series', '3')], outgoing: [] }
      }
      if (issueId === 90) {
        return { issue_id: 90, incoming: [incomingEdge(55, 17, 'Original Roll', '1')], outgoing: [] }
      }
      return { issue_id: issueId, incoming: [], outgoing: [] }
    })

    renderGroups(17)

    expect(await screen.findByText(/contains a cycle/)).toBeInTheDocument()
  })

  it('renders depth-limit diagnostics for a chain deeper than the bounded walk', async () => {
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    // SAFETY: test-only IssueCard stub includes the fields this component reads; full generated shape is not needed.
    fetchCardsSpy.mockImplementation(async (ids) => ids.map((issueId) => ({
      issue_id: issueId,
      thread_id: 1000 + issueId,
      thread_title: `Series ${issueId}`,
      issue_number: String(issueId),
      status: 'unread',
    }) as never))
    mockedGetIssueDependencies.mockImplementation(async (issueId) => {
      const next = issueId === 55 ? 100 : issueId + 1
      return {
        issue_id: issueId,
        incoming: [incomingEdge(next, 1000 + next, `Series ${next}`, String(next))],
        outgoing: [],
      }
    })

    renderGroups(17)

    expect(await screen.findByText(/deeper than ComicPile can safely traverse/)).toBeInTheDocument()
  })

  it('switches to the selected readable prerequisite and refreshes scoped guidance', async () => {
    const user = userEvent.setup()
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })
    mockedSwitchPrerequisite.mockResolvedValue({
      original_thread_id: 17,
      target_thread_id: 9,
      target_thread_title: 'Earlier Series',
      target_issue_id: 90,
      target_issue_number: '3',
      changed: true,
    })
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(mockedSwitchPrerequisite).toHaveBeenCalledWith({ node_type: 'issue', node_id: 90 })
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.dependencies.all })
    expect(mockedBootstrapGet).not.toHaveBeenCalled()
    expect(readRollPendingSelection(null)).toMatchObject({ threadId: 9, issueId: 90 })
    invalidateSpy.mockRestore()
  })

  it('reports a successful switch separately when refreshing guidance fails', async () => {
    const user = userEvent.setup()
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })
    mockedSwitchPrerequisite.mockResolvedValue({
      original_thread_id: 17,
      target_thread_id: 9,
      target_thread_title: 'Earlier Series',
      target_issue_id: 90,
      target_issue_number: '3',
      changed: true,
    })
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockRejectedValue(new Error('refresh failed'))

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByText(/The roll switched/)).toBeInTheDocument()
    expect(screen.getByText(/could not refresh/)).toBeInTheDocument()
    invalidateSpy.mockRestore()
  })

  it('keeps the original roll and refreshes guidance when the switch becomes stale', async () => {
    const user = userEvent.setup()
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })
    mockedSwitchPrerequisite.mockRejectedValue(new Error('stale'))

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByText(/guidance has been refreshed/)).toBeInTheDocument()
    expect(screen.getByText('Your original roll is still preserved.')).toBeInTheDocument()
  })

  it('uses neutral copy when a network failure leaves the switch outcome ambiguous', async () => {
    const user = userEvent.setup()
    mockedUseRollPendingSelection.mockReturnValue(makePendingSelection())
    mockUnreadCards([90])
    mockedGetIssueDependencies.mockResolvedValue({
      issue_id: 55,
      incoming: [incomingEdge(90, 9, 'Earlier Series', '3')],
      outgoing: [],
    })
    mockedIsAmbiguousNetworkFailure.mockReturnValue(true)
    mockedSwitchPrerequisite.mockRejectedValue(new Error('Network Error'))

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByText(/could not confirm whether the roll switched/)).toBeInTheDocument()
    expect(screen.queryByText(/switch failed/)).not.toBeInTheDocument()
  })
})
