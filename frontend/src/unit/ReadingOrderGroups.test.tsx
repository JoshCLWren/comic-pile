import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ReadingOrderGroups } from '../pages/RollPage/components/ReadingOrderGroups'
import { useDependencyGroups } from '../hooks/useDependencyGroups'
import {
  fetchAndPublishRollBootstrap,
  isAmbiguousNetworkFailure,
} from '../hooks/rollMutationReconciliation'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import { issueCardsApi } from '../services/issueCardsApi'
vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

vi.mock('../hooks/useDependencyGroups', () => ({
  useDependencyGroups: vi.fn(),
}))
vi.mock('../hooks/useRollBootstrap', () => ({
  useRollBootstrap: vi.fn(),
}))
vi.mock('../hooks/rollMutationReconciliation', () => ({
  fetchAndPublishRollBootstrap: vi.fn(),
  isAmbiguousNetworkFailure: vi.fn(),
}))
vi.mock('../services/rollBootstrapApi', () => ({
  rollBootstrapApi: {
    switchPrerequisite: vi.fn(),
  },
}))

const mockedUseDependencyGroups = vi.mocked(useDependencyGroups)
const mockedUseRollBootstrap = vi.mocked(useRollBootstrap)
const mockedSwitchPrerequisite = vi.mocked(rollBootstrapApi.switchPrerequisite)
const mockedFetchAndPublishRollBootstrap = vi.mocked(fetchAndPublishRollBootstrap)
const mockedIsAmbiguousNetworkFailure = vi.mocked(isAmbiguousNetworkFailure)

const recovery = {
  original_thread_id: 17,
  original_thread_title: 'Original Roll',
  direct_blockers: [{
    rule_id: 1,
    source_type: 'issue' as const,
    source_id: 90,
    source_label: 'Earlier Series #3',
    satisfaction_type: 'item_read' as const,
    satisfied: false as const,
    causing_issue_ids: [90],
    causing_member_issue_ids: [],
    note: null,
  }],
  readable_prerequisites: [{
    node_type: 'issue' as const,
    node_id: 90,
    label: 'Earlier Series #3',
  }],
}

const bootstrapWithRecovery = {
  session_id: 1,
  user_id: 1,
  current_die: 8,
  manual_die: null,
  pending_thread_id: 17,
  last_rolled_result: 4,
  session_mode: {
    active_bandwidth: null,
    predicted_bandwidth: null,
    bandwidth_confidence: null,
    bandwidth_source: null,
    bandwidth_version: null,
    active_intent: null,
    predicted_intent: null,
    intent_confidence: null,
    intent_source: null,
    intent_version: null,
    session_mode_correction_guidance: null,
  },
  active_thread: null,
  roll_recovery: recovery,
  roll_pool: [],
  snoozed_threads: [],
  snoozed_count: 0,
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
    mockedUseDependencyGroups.mockReset()
    mockedUseRollBootstrap.mockReset()
    mockedSwitchPrerequisite.mockReset()
    mockedFetchAndPublishRollBootstrap.mockReset()
    mockedIsAmbiguousNetworkFailure.mockReset()
    mockedIsAmbiguousNetworkFailure.mockReturnValue(false)
    mockedUseRollBootstrap.mockReturnValue({
      data: null,
      isPending: false,
      isError: false,
      error: null,
      failureCount: 0,
      isRetrying: false,
      refetch: vi.fn(),
    })
  })

  it('renders nothing when there is no active thread', () => {
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })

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
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })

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

  it('switches to the selected readable prerequisite and publishes fresh Roll state', async () => {
    const user = userEvent.setup()
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedUseRollBootstrap.mockReturnValue({
      data: bootstrapWithRecovery,
      isPending: false,
      isError: false,
      error: null,
      failureCount: 0,
      isRetrying: false,
      refetch: vi.fn(),
    })
    mockedSwitchPrerequisite.mockResolvedValue({
      original_thread_id: 17,
      target_thread_id: 9,
      target_thread_title: 'Earlier Series',
      target_issue_id: 90,
      target_issue_number: '3',
      changed: true,
    })
    // SAFETY: mock payload supplies only the fields this test asserts
    mockedFetchAndPublishRollBootstrap.mockResolvedValue({} as never)

    renderGroups(17)
    await user.click(screen.getByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(mockedSwitchPrerequisite).toHaveBeenCalledWith({ node_type: 'issue', node_id: 90 })
    expect(mockedFetchAndPublishRollBootstrap).toHaveBeenCalledTimes(1)
  })

  it('keeps non-canonical and crossover references out of the pending roll switch', async () => {
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedUseRollBootstrap.mockReturnValue({
      data: {
        ...bootstrapWithRecovery,
        roll_recovery: {
          ...recovery,
          readable_prerequisites: [
            { node_type: 'issue', node_id: 0, label: 'Unresolved issue #0' },
            { node_type: 'crossover', node_id: 40, label: 'Event chapter' },
          ],
        },
      },
      isPending: false,
      isError: false,
      error: null,
      failureCount: 0,
      isRetrying: false,
      refetch: vi.fn(),
    })

    renderGroups(17)

    expect(screen.queryByRole('button', { name: /Unresolved issue|Event chapter/ })).not.toBeInTheDocument()
    expect(screen.queryByTestId('issue-card-trigger-0')).not.toBeInTheDocument()
    expect(mockedSwitchPrerequisite).not.toHaveBeenCalled()
  })

  it('reports a successful switch separately when refreshing guidance fails', async () => {
    const user = userEvent.setup()
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedUseRollBootstrap.mockReturnValue({
      data: bootstrapWithRecovery,
      isPending: false,
      isError: false,
      error: null,
      failureCount: 0,
      isRetrying: false,
      refetch: vi.fn(),
    })
    mockedSwitchPrerequisite.mockResolvedValue({
      original_thread_id: 17,
      target_thread_id: 9,
      target_thread_title: 'Earlier Series',
      target_issue_id: 90,
      target_issue_number: '3',
      changed: true,
    })
    mockedFetchAndPublishRollBootstrap.mockRejectedValue(new Error('refresh failed'))

    renderGroups(17)
    await user.click(screen.getByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByRole('alert')).toHaveTextContent('The roll switched')
    expect(screen.getByRole('alert')).toHaveTextContent('could not refresh')
  })

  it('keeps the original roll and refreshes guidance when the switch becomes stale', async () => {
    const user = userEvent.setup()
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedUseRollBootstrap.mockReturnValue({
      data: bootstrapWithRecovery,
      isPending: false,
      isError: false,
      error: null,
      failureCount: 0,
      isRetrying: false,
      refetch: vi.fn(),
    })
    mockedSwitchPrerequisite.mockRejectedValue(new Error('stale'))
    // SAFETY: mock payload supplies only the fields this test asserts
    mockedFetchAndPublishRollBootstrap.mockResolvedValue({} as never)

    renderGroups(17)
    await user.click(screen.getByRole('button', { name: /Earlier Series #3.*Read now/i }))

    await waitFor(() => expect(mockedFetchAndPublishRollBootstrap).toHaveBeenCalledTimes(1))
    expect(screen.getByRole('alert')).toHaveTextContent('guidance has been refreshed')
    expect(screen.getByText('Your original roll is still preserved.')).toBeInTheDocument()
  })

  it('uses neutral copy when a network failure leaves the switch outcome ambiguous', async () => {
    const user = userEvent.setup()
    mockedUseDependencyGroups.mockReturnValue({ groups: [], isLoading: false, error: null })
    mockedUseRollBootstrap.mockReturnValue({
      data: bootstrapWithRecovery,
      isPending: false,
      isError: false,
      error: null,
      failureCount: 0,
      isRetrying: false,
      refetch: vi.fn(),
    })
    mockedIsAmbiguousNetworkFailure.mockReturnValue(true)
    mockedSwitchPrerequisite.mockRejectedValue(new Error('Network Error'))
    // SAFETY: mock payload supplies only the fields this test asserts
    mockedFetchAndPublishRollBootstrap.mockResolvedValue({} as never)

    renderGroups(17)
    await user.click(screen.getByRole('button', { name: /Earlier Series #3.*Read now/i }))

    expect(await screen.findByRole('alert')).toHaveTextContent('could not confirm whether the roll switched')
    expect(screen.getByRole('alert')).not.toHaveTextContent('switch failed')
  })
})
