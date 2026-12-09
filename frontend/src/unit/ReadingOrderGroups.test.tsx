import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ReadingOrderGroups } from '../pages/RollPage/components/ReadingOrderGroups'
import { useDependencyGroups } from '../hooks/useDependencyGroups'
import { dependenciesApi } from '../services/api-dependencies'
import { issueCardsApi } from '../services/issueCardsApi'
import { rollApi } from '../services/api-roll'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import {
  clearAllRollPendingSelections,
  seedRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'

vi.mock('../hooks/useDependencyGroups', () => ({
  useDependencyGroups: vi.fn(),
}))
vi.mock('../services/api-dependencies', () => ({
  dependenciesApi: {
    getIssueDependencies: vi.fn(),
    getBatchBlockingInfo: vi.fn(),
  },
}))
vi.mock('../services/api-roll', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-roll')>()
  return {
    ...actual,
    rollApi: { ...actual.rollApi, switchPrerequisite: vi.fn() },
  }
})

const mockedUseDependencyGroups = vi.mocked(useDependencyGroups)
const mockedGetIssueDependencies = vi.mocked(dependenciesApi.getIssueDependencies)
const mockedGetBatchBlockingInfo = vi.mocked(dependenciesApi.getBatchBlockingInfo)
const mockedSwitchPrerequisite = vi.mocked(rollApi.switchPrerequisite)
const fetchCardsSpy = vi.spyOn(issueCardsApi, 'fetchCards')

/** Seed the browser-owned pending issue whose prerequisites block the roll. */
function seedBlockedPending(): void {
  seedRollPendingSelectionFromOffer(null, {
    thread_id: 17,
    title: 'Original Roll',
    issue_id: 55,
    issue_number: '1',
    result: 4,
  })
}

// SAFETY: the literal carries every field the dependencies query reads; the
// `as never` only satisfies the mock's mockResolvedValue narrowing.
const blockedDependencies = {
  issue_id: 55,
  incoming: [{
    dependency_id: 1,
    source_issue_id: 90,
    source_issue_number: '3',
    source_thread_id: 9,
    source_thread_title: 'Earlier Series',
  }],
  outgoing: [],
} as never

function mockBlockedDependencies(): void {
  mockedGetIssueDependencies.mockResolvedValue(blockedDependencies)
  // SAFETY: the literal is a complete batch-blocking response; the `as never`
  // only satisfies the mock's mockResolvedValue narrowing.
  mockedGetBatchBlockingInfo.mockResolvedValue({
    threads: {
      9: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] },
    },
  } as never)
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
    clearAllRollPendingSelections()
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedGetIssueDependencies.mockResolvedValue({ issue_id: 55, incoming: [], outgoing: [] })
    // SAFETY: an empty batch-blocking payload is a complete response for the empty fixture.
    mockedGetBatchBlockingInfo.mockResolvedValue({ threads: {} } as never)
    fetchCardsSpy.mockResolvedValue([
      // SAFETY: only the fields the recovery proof/card trigger read are exercised.
      {
        issue_id: 90,
        thread_id: 9,
        thread_title: 'Earlier Series',
        issue_number: '3',
        status: 'unread',
      } as never,
    ])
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

  it('renders direct blockers and readable prerequisites from dependency diagnostics with no bootstrap request (#6496)', async () => {
    seedBlockedPending()
    mockBlockedDependencies()

    renderGroups(17)

    expect(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i })).toBeInTheDocument()
    expect(screen.getAllByText('Original Roll').length).toBeGreaterThan(0)
    expect(mockedGetIssueDependencies).toHaveBeenCalledWith(55)
  })

  it('renders no recovery card for an unblocked pending issue', async () => {
    seedBlockedPending()

    const { container } = renderGroups(17)

    await waitFor(() => expect(mockedGetIssueDependencies).toHaveBeenCalledWith(55))
    await waitFor(() => expect(container).toBeEmptyDOMElement())
  })

  it('switches to the selected readable prerequisite and refreshes scoped Roll state', async () => {
    const user = userEvent.setup()
    seedBlockedPending()
    mockBlockedDependencies()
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
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.roll.dieState(), exact: true })
    invalidateSpy.mockRestore()
  })

  it('reports a successful switch separately when refreshing guidance fails', async () => {
    const user = userEvent.setup()
    seedBlockedPending()
    mockBlockedDependencies()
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

    expect(await screen.findByRole('alert')).toHaveTextContent('The roll switched')
    expect(screen.getByRole('alert')).toHaveTextContent('could not refresh')
    invalidateSpy.mockRestore()
  })

  it('keeps the original roll and refreshes guidance when the switch becomes stale', async () => {
    const user = userEvent.setup()
    seedBlockedPending()
    mockBlockedDependencies()
    mockedSwitchPrerequisite.mockRejectedValue(new Error('stale'))

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByRole('alert')).toHaveTextContent('guidance has been refreshed')
    expect(screen.getByText('Your original roll is still preserved.')).toBeInTheDocument()
  })

  it('uses neutral copy when a network failure leaves the switch outcome ambiguous', async () => {
    const user = userEvent.setup()
    seedBlockedPending()
    mockBlockedDependencies()
    mockedSwitchPrerequisite.mockRejectedValue(new Error('Network Error'))

    renderGroups(17)
    await user.click(await screen.findByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByRole('alert')).toHaveTextContent('could not confirm whether the roll switched')
    expect(screen.getByRole('alert')).not.toHaveTextContent('switch failed')
  })
})
