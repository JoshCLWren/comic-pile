import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ReadingGraphProblemCard } from '../components/ReadingGraphProblemCard'
import type { AxiosAdapter } from 'axios'
import api from '../services/api'
import { queryKeys } from '../query/queryKeys'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'

const GRAPH = 'GET /api/v2/reading-graph'
const CARDS = 'POST /api/v2/issues/cards'
const REPAIR = '/v2/reading-graph/repairs'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let graphReplies: unknown[]
let repairReplies: LedgerResponse[]
let repairBodies: unknown[]

function nextReply<T>(replies: T[]): T | undefined {
  return replies.length > 1 ? replies.shift() : replies[0]
}

const graphWithCycle = {
  status: 'cycle' as const,
  cycles: [
    {
      message: 'Reading constraint cycle: 142 -> 130',
      edges: [
        {
          source: {
            issue_id: 11,
            issue_number: '142',
            thread_id: 8,
            series_title: 'B.P.R.D.',
          },
          target: {
            issue_id: 12,
            issue_number: '130',
            thread_id: 8,
            series_title: 'B.P.R.D.',
          },
          origin: 'list Julix strict order',
          kind: 'strict_order',
          list_id: 7,
          list_name: 'Julix',
          prerequisite_id: null,
        },
      ],
    },
  ],
  cyclic_issue_ids: [11, 12],
  affected_lists: [{ list_id: 7, name: 'Julix', mode: 'strict' }],
  affected_threads: [{ thread_id: 8, title: 'B.P.R.D.' }],
  repairs: [
    {
      action: 'delete_list' as const,
      label: 'Delete Reading List “Julix”',
      detail: 'Removes this list’s ordering constraints. Reading history is preserved.',
      list_id: 7,
      issue_id: null,
      prerequisite_id: null,
    },
  ],
  unresolved_reference_count: 0,
}

const healthyGraph = {
  status: 'ok' as const,
  cycles: [],
  cyclic_issue_ids: [],
  affected_lists: [],
  affected_threads: [],
  repairs: [],
  unresolved_reference_count: 0,
}

function renderCard({ enabled }: { enabled?: boolean } = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  if (enabled === false) {
    // A previous screen may have cached a problem; a gated caller must not
    // render it before its own authoritative compact status arrives.
    client.setQueryData(queryKeys.readingGraph.status(), graphWithCycle)
  }
  return render(
    <QueryClientProvider client={client}>
      <ReadingGraphProblemCard enabled={enabled} />
    </QueryClientProvider>,
  )
}

/** Drain promise continuations instead of sleeping (#7152); a disabled read never schedules work. */
async function drainSettledWork(rounds = 10): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

beforeEach(() => {
  graphReplies = [healthyGraph]
  repairReplies = []
  repairBodies = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [GRAPH]: () => ({ data: nextReply(graphReplies) }),
      [`POST /api${REPAIR}`]: () => nextReply(repairReplies),
      [CARDS]: () => ({ data: { items: [] } }),
      'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'fixture-token' } }),
    },
  })
  const adapter = api.defaults.adapter
  // SAFETY: installNetworkLedger installed an AxiosAdapter on this same client.
  const installed = adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.method === 'post' && config.url === REPAIR) {
      repairBodies.push(JSON.parse(String(config.data)))
    }
    return installed(config)
  }
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
  expect(ledger.unhandled()).toEqual([])
})

describe('ReadingGraphProblemCard', () => {
  it('renders a persisted cycle with its readable edges and repairs it only after preview', async () => {
    graphReplies = [graphWithCycle, healthyGraph]
    repairReplies = [false, true].map(applied => ({
      data: {
        applied,
        status_before: 'cycle',
        status_after: 'ok',
        removed: 'Reading List deleted',
        graph: healthyGraph,
      },
    }))

    renderCard()

    expect(await screen.findByText('Reading order needs repair')).toBeInTheDocument()
    expect(screen.getAllByText(/B\.P\.R\.D\. #142/).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/B\.P\.R\.D\. #130/).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/Julix strict order/).length).toBeGreaterThan(0)

    await userEvent.click(screen.getByRole('button', { name: /Delete Reading List/ }))
    await waitFor(() =>
      expect(repairBodies[0]).toEqual({
        action: 'delete_list',
        list_id: 7,
        issue_id: null,
        prerequisite_id: null,
        confirm: false,
      }),
    )
    expect(await screen.findByText('Reading List deleted')).toBeInTheDocument()
    expect(screen.getByText(/Reading history is preserved/)).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Apply repair' }))
    await waitFor(() =>
      expect(repairBodies[1]).toEqual({
        action: 'delete_list',
        list_id: 7,
        issue_id: null,
        prerequisite_id: null,
        confirm: true,
      }),
    )
    await waitFor(() =>
      expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument(),
    )
    expect(repairBodies).toHaveLength(2)
  })

  it('stays hidden for a healthy graph', async () => {
    renderCard()
    await waitFor(() => expect(ledger.summary()[GRAPH]).toBe(1))
    expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument()
  })

  it('stays hidden for a malformed graph response instead of crashing the page', async () => {
    graphReplies = [{}]
    renderCard()
    await waitFor(() => expect(ledger.summary()[GRAPH]).toBe(1))
    expect(screen.queryByTestId('reading-graph-problem')).not.toBeInTheDocument()
  })

  it('reads nothing and renders no cached problem when its caller withholds the detailed read', async () => {
    graphReplies = [graphWithCycle]

    renderCard({ enabled: false })

    await drainSettledWork()
    expect(ledger.summary()[GRAPH]).toBeUndefined()
    expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument()
  })

  it('explains an invalid reference without cycle edges or repair buttons', async () => {
    graphReplies = [{ ...healthyGraph, status: 'invalid', unresolved_reference_count: 2 }]
    renderCard()

    expect(await screen.findByText('Missing reference')).toBeInTheDocument()
    expect(screen.getByText(/2 stored row references a missing issue or series/)).toBeInTheDocument()
    expect(screen.getByText(/No automatic repair was found/)).toBeInTheDocument()
    expect(ledger.summary()[CARDS]).toBeUndefined()
  })

  it('names an edge-less cycle generically and lets the owner cancel a preview that leaves a problem', async () => {
    graphReplies = [{ ...graphWithCycle, cycles: [{ message: 'empty cycle', edges: [] }] }]
    repairReplies = [{ data: {
      applied: false,
      status_before: 'cycle',
      status_after: 'cycle',
      removed: 'One constraint removed',
      graph: graphWithCycle,
    } }]
    renderCard()

    expect(await screen.findByText('A stored ordering cycle was found.')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: /Delete Reading List/ }))
    expect(await screen.findByText(/another ordering problem remains/)).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByText('One constraint removed')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Delete Reading List/ })).toBeInTheDocument()
  })

  it('renders nothing for a partial payload without a problem status instead of crashing', async () => {
    // The empty payload models the partial graph response (`{}`) that
    // crashed the card with "current.cycles is not iterable" in CI; the
    // component only reads status/cycles from it.
    graphReplies = [{ status: undefined, cycles: [] }]
    renderCard()
    await waitFor(() => expect(ledger.summary()[GRAPH]).toBe(1))
    expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument()
  })

  it('renders an invalid reference payload that omits cycles', async () => {
    // The payload drops only the cycles field; repairs and the other
    // fields keep the healthy-graph shape the invalid branch reads.
    graphReplies = [{ ...healthyGraph, status: 'invalid', cycles: undefined }]
    renderCard()

    expect(await screen.findByText('Missing reference')).toBeInTheDocument()
    expect(ledger.summary()[CARDS]).toBeUndefined()
  })

  it('shows a retryable error when the repair preview fails', async () => {
    graphReplies = [graphWithCycle]
    repairReplies = [{ status: 500, data: { detail: 'fixture repair failure' } }]
    renderCard()

    await userEvent.click(await screen.findByRole('button', { name: /Delete Reading List/ }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not repair the reading order')
  })

  it('bounds the recovery cards batch for an oversized cycle payload', async () => {
    // Six cycles of 60 edges each with entirely distinct issue ids: far past
    // the server's reported-edge budget. The card renders only the first 8
    // edges per cycle and scans at most 40 edges in total for card ids, so
    // the one cards batch carries exactly the first 8 edges of the first 5
    // cycles: 40 edges, 80 issues.
    const edge = (n: number) => ({
      source: { issue_id: 1000 + n * 2, issue_number: `${n}`, thread_id: 8, series_title: 'B.P.R.D.' },
      target: { issue_id: 1001 + n * 2, issue_number: `${n}`, thread_id: 8, series_title: 'B.P.R.D.' },
      origin: 'list Julix strict order',
      kind: 'strict_order',
      list_id: 7,
      list_name: 'Julix',
      prerequisite_id: null,
    })
    graphReplies = [{
      ...graphWithCycle,
      cycles: Array.from({ length: 6 }, (_, cycle) => ({
        message: `oversized cycle ${cycle}`,
        edges: Array.from({ length: 60 }, (_, index) => edge(cycle * 60 + index)),
      })),
    }]

    renderCard()

    expect(await screen.findByText('Reading order needs repair')).toBeInTheDocument()
    await waitFor(() => expect(ledger.summary()[CARDS]).toBe(1))
    const cardRequests = ledger.requests().filter((request) => request.url === CARDS)
    expect(cardRequests).toHaveLength(1)
    // SAFETY: the ledger recorded exactly one POST to the cards endpoint above, whose body is { issue_ids }.
    const body = JSON.parse(cardRequests[0].body!) as { issue_ids: number[] }
    const expectedIds = Array.from({ length: 5 }, (_, cycle) =>
      Array.from({ length: 8 }, (_, index) => {
        const n = cycle * 60 + index
        return [1000 + n * 2, 1001 + n * 2]
      }),
    ).flat(2).sort((a, b) => a - b)
    expect(body.issue_ids).toEqual(expectedIds)
  })
})
