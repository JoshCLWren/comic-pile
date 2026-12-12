/**
 * Roll request budget for the reading-graph recovery card (#6686).
 *
 * The eligible-pool projection already evaluates the canonical Reading List
 * snapshot, so Roll must not call the audit-heavy detailed graph read unless
 * that compact status reports a real problem (or is unavailable). These probes
 * mount the real page through the real service layer with only the HTTP
 * transport doubled.
 */
import { StrictMode, type ReactNode } from 'react'
import { QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { setDefaultHttpClient } from '../services/httpClient'
import { createAppQueryClient } from '../query/queryClient'
import RollPage from '../pages/RollPage'
import { createRequestRecorder, type RecordedCall } from './requestRecorder'

function Providers({ children }: { children: ReactNode }) {
  return (
    <BugReportRestoreProvider>
      <ToastProvider>{children}</ToastProvider>
    </BugReportRestoreProvider>
  )
}

function renderRoll() {
  const client = createAppQueryClient()
  const defaults = client.getDefaultOptions()
  client.setDefaultOptions({
    queries: { ...(defaults.queries ?? {}), retry: false },
    mutations: { ...(defaults.mutations ?? {}), retry: false },
  })
  return render(
    <StrictMode>
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/']}>
          <Providers>
            <RollPage />
          </Providers>
        </MemoryRouter>
      </QueryClientProvider>
    </StrictMode>,
  )
}

function countRequests(calls: RecordedCall[], method: string, url: string): number {
  return calls.filter((call) => call.method === method && call.url === url).length
}

async function drainSettledWork(rounds = 10): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

// Faithful native v2 Roll bootstrap: the real shape `adaptRollV2Bootstrap`
// turns into the retained Roll projection.
const rollBootstrap = {
  session_id: 1,
  user_id: 1,
  current_die: 20,
  manual_die: null,
  pending_thread_id: null,
  last_rolled_result: null,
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
  snoozed_threads: [],
  snoozed_count: 0,
  last_read: null,
  bandwidth: {
    predicted_bandwidth: null,
    active_bandwidth: null,
    confidence: null,
    source: null,
    mode_version: null,
  },
  rollable: [
    {
      thread: { id: 44, title: 'Pooled Saga', tags: [] },
      issue: { id: 401, number: '1' },
      identity: {
        source: 'unavailable' as const,
        canonical_series_id: null,
        state: 'unresolved' as const,
        series_mapping_state: 'unresolved' as const,
      },
      reader: {
        latest_rating: null,
        average_rating: null,
        rating_count: null,
        read_count: null,
        issue_count: null,
        progress_scope: 'thread' as const,
      },
      routes: [{ kind: 'group' as const, name: 'Read next' }],
      overflow_routes_count: 0,
    },
  ],
  pool_reason: 'ready' as const,
}

const dieState = {
  die: 20,
  ladder: [2, 4, 6, 8, 10, 12, 20],
  default_die: 20,
  last_roll: null,
}

const tagFilters = {
  active: false,
  include_tags: [],
  exclude_tags: [],
  include_mode: 'any',
}

function eligible(graphStatus: 'ok' | 'cycle' | 'invalid') {
  return {
    die: 20,
    issue_ids: [401],
    thread_ids: [44],
    pool_reason: 'ready',
    graph_status: graphStatus,
  }
}

const healthyGraph = {
  status: 'ok',
  cycles: [],
  cyclic_issue_ids: [],
  affected_lists: [],
  affected_threads: [],
  repairs: [],
  unresolved_reference_count: 0,
  frontier_audit: null,
}

const cycleGraph = {
  status: 'cycle',
  cycles: [{ message: 'Reading constraint cycle', edges: [] }],
  cyclic_issue_ids: [11],
  affected_lists: [{ list_id: 7, name: 'Julix', mode: 'strict' }],
  affected_threads: [{ thread_id: 8, title: 'B.P.R.D.' }],
  repairs: [
    {
      action: 'delete_list',
      label: 'Delete Reading List “Julix”',
      detail: 'Removes this list’s ordering constraints. Reading history is preserved.',
      list_id: 7,
      issue_id: null,
      prerequisite_id: null,
    },
  ],
  unresolved_reference_count: 0,
  frontier_audit: null,
}

describe('Roll reading-graph diagnostics', () => {
  it('never reads the detailed graph on a healthy Roll startup', async () => {
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/roll/bootstrap') return rollBootstrap
      if (call.url === '/v2/roll/die-state') return dieState
      if (call.url === '/v2/roll/eligible-issue-ids') return eligible('ok')
      if (call.url === '/v2/roll/tagFilters') return tagFilters
      if (call.url === '/v2/issues/cards') return { items: [] }
      if (call.url === '/v2/reading-graph') return healthyGraph
      return {}
    })
    setDefaultHttpClient(client)

    renderRoll()

    await screen.findByTestId('roll-workspace')
    await drainSettledWork()
    expect(countRequests(calls, 'GET', '/v2/roll/eligible-issue-ids')).toBe(1)
    expect(calls.filter((call) => call.url === '/v2/reading-graph')).toEqual([])
  })

  it('reads the detailed graph once when the eligible pool reports a cycle', async () => {
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/roll/bootstrap') return rollBootstrap
      if (call.url === '/v2/roll/die-state') return dieState
      if (call.url === '/v2/roll/eligible-issue-ids') return eligible('cycle')
      if (call.url === '/v2/roll/tagFilters') return tagFilters
      if (call.url === '/v2/issues/cards') return { items: [] }
      if (call.url === '/v2/reading-graph') return cycleGraph
      return {}
    })
    setDefaultHttpClient(client)

    renderRoll()

    expect(await screen.findByText('Reading order needs repair')).toBeInTheDocument()
    await drainSettledWork()

    // A cycle is a real problem even though the d20 still has a candidate:
    // exactly one detailed read, never zero and never a retry loop.
    expect(countRequests(calls, 'GET', '/v2/reading-graph')).toBe(1)
  })

  it('never treats a failed compact status read as healthy', async () => {
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/roll/bootstrap') return rollBootstrap
      if (call.url === '/v2/roll/die-state') return dieState
      if (call.url === '/v2/roll/eligible-issue-ids') {
        throw new Error('eligible pool unavailable')
      }
      if (call.url === '/v2/roll/tagFilters') return tagFilters
      if (call.url === '/v2/issues/cards') return { items: [] }
      if (call.url === '/v2/reading-graph') return healthyGraph
      return {}
    })
    setDefaultHttpClient(client)

    renderRoll()

    await screen.findByTestId('roll-workspace')
    await waitFor(() =>
      expect(countRequests(calls, 'GET', '/v2/reading-graph')).toBe(1),
    )
    await drainSettledWork()
    expect(countRequests(calls, 'GET', '/v2/reading-graph')).toBe(1)
  })

  it('previews, applies and refetches after a Roll-reported cycle', async () => {
    let graphReads = 0
    let eligibleReads = 0
    let repairWrites = 0
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/roll/bootstrap') return rollBootstrap
      if (call.url === '/v2/roll/die-state') return dieState
      if (call.url === '/v2/roll/eligible-issue-ids') {
        eligibleReads += 1
        return eligible('cycle')
      }
      if (call.url === '/v2/roll/tagFilters') return tagFilters
      if (call.url === '/v2/issues/cards') return { items: [] }
      if (call.url === '/v2/reading-graph') {
        graphReads += 1
        return graphReads === 1 ? cycleGraph : healthyGraph
      }
      if (call.url === '/v2/reading-graph/repairs') {
        repairWrites += 1
        return {
          applied: repairWrites > 1,
          status_before: 'cycle',
          status_after: 'ok',
          removed: 'Reading List deleted',
          graph: healthyGraph,
        }
      }
      return {}
    })
    setDefaultHttpClient(client)

    renderRoll()

    await userEvent.click(
      await screen.findByRole('button', { name: /Delete Reading List/ }),
    )
    expect(await screen.findByText('Reading List deleted')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Apply repair' }))

    await waitFor(() =>
      expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument(),
    )
    expect(repairWrites).toBe(2)
    // The applied repair invalidates the authoritative graph and the Roll
    // eligibility projection, so both re-read instead of trusting their
    // pre-repair snapshots.
    expect(graphReads).toBe(2)
    expect(eligibleReads).toBe(2)
    expect(countRequests(calls, 'POST', '/v2/reading-graph/repairs')).toBe(2)
  })
})
