import { beforeEach, describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ReadingGraphProblemCard } from '../components/ReadingGraphProblemCard'
import { readingGraphProblemApi } from '../services/api-reading-graph'
import type { ReadingGraphResponse } from '../services/api-reading-graph'
import { issueCardsApi } from '../services/issueCardsApi'
import { queryKeys } from '../query/queryKeys'
import { cast } from '../utils/cast'
vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

vi.mock('../services/api-reading-graph', () => ({
  readingGraphProblemApi: {
    getGraph: vi.fn(),
    repair: vi.fn(),
  },
}))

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

beforeEach(() => {
  vi.clearAllMocks()
})

describe('ReadingGraphProblemCard', () => {
  it('renders a persisted cycle with its readable edges and repairs it only after preview', async () => {
    const getGraph = vi.mocked(readingGraphProblemApi.getGraph)
    const repair = vi.mocked(readingGraphProblemApi.repair)
    getGraph.mockResolvedValueOnce(graphWithCycle).mockResolvedValue(healthyGraph)
    repair
      .mockResolvedValueOnce({
        applied: false,
        status_before: 'cycle',
        status_after: 'ok',
        removed: 'Reading List deleted',
        graph: healthyGraph,
      })
      .mockResolvedValueOnce({
        applied: true,
        status_before: 'cycle',
        status_after: 'ok',
        removed: 'Reading List deleted',
        graph: healthyGraph,
      })

    renderCard()

    expect(await screen.findByText('Reading order needs repair')).toBeInTheDocument()
    expect(screen.getAllByText(/B\.P\.R\.D\. #142/).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/B\.P\.R\.D\. #130/).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/Julix strict order/).length).toBeGreaterThan(0)

    await userEvent.click(screen.getByRole('button', { name: /Delete Reading List/ }))
    await waitFor(() =>
      expect(repair).toHaveBeenNthCalledWith(1, {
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
      expect(repair).toHaveBeenNthCalledWith(2, {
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
  })

  it('stays hidden for a healthy graph', async () => {
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue(healthyGraph)
    renderCard()
    await waitFor(() => expect(readingGraphProblemApi.getGraph).toHaveBeenCalledTimes(1))
    expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument()
  })

  it('stays hidden for a malformed graph response instead of crashing the page', async () => {
    // SAFETY: the mock deliberately omits every server field to model the
    // malformed payload the guard under test must survive; no field is read.
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue({} as ReadingGraphResponse)
    renderCard()
    await waitFor(() => expect(readingGraphProblemApi.getGraph).toHaveBeenCalledTimes(1))
    expect(screen.queryByTestId('reading-graph-problem')).not.toBeInTheDocument()
  })

  it('reads nothing and renders no cached problem when its caller withholds the detailed read', async () => {
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue(graphWithCycle)

    renderCard({ enabled: false })

    await new Promise((resolve) => setTimeout(resolve, 25))
    expect(readingGraphProblemApi.getGraph).not.toHaveBeenCalled()
    expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument()
  })

  it('explains an invalid reference without cycle edges or repair buttons', async () => {
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue({
      ...healthyGraph,
      status: 'invalid' as const,
      unresolved_reference_count: 2,
    })
    renderCard()

    expect(await screen.findByText('Missing reference')).toBeInTheDocument()
    expect(screen.getByText(/2 stored row references a missing issue or series/)).toBeInTheDocument()
    expect(screen.getByText(/No automatic repair was found/)).toBeInTheDocument()
    expect(issueCardsApi.fetchCards).not.toHaveBeenCalled()
  })

  it('names an edge-less cycle generically and lets the owner cancel a preview that leaves a problem', async () => {
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue({
      ...graphWithCycle,
      cycles: [{ message: 'empty cycle', edges: [] }],
    })
    vi.mocked(readingGraphProblemApi.repair).mockResolvedValue({
      applied: false,
      status_before: 'cycle',
      status_after: 'cycle',
      removed: 'One constraint removed',
      graph: graphWithCycle,
    })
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
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue(cast<typeof healthyGraph>({}))
    renderCard()
    await waitFor(() => expect(readingGraphProblemApi.getGraph).toHaveBeenCalledTimes(1))
    expect(screen.queryByText('Reading order needs repair')).not.toBeInTheDocument()
  })

  it('renders an invalid reference payload that omits cycles', async () => {
    // The payload drops only the cycles field; repairs and the other
    // fields keep the healthy-graph shape the invalid branch reads.
    const invalidWithoutCycles = cast<typeof healthyGraph>({
      ...healthyGraph,
      status: 'invalid' as const,
      cycles: undefined,
    })
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue(invalidWithoutCycles)
    renderCard()

    expect(await screen.findByText('Missing reference')).toBeInTheDocument()
    expect(issueCardsApi.fetchCards).not.toHaveBeenCalled()
  })

  it('shows a retryable error when the repair preview fails', async () => {
    vi.mocked(readingGraphProblemApi.getGraph).mockResolvedValue(graphWithCycle)
    vi.mocked(readingGraphProblemApi.repair).mockRejectedValue(new Error('boom'))
    renderCard()

    await userEvent.click(await screen.findByRole('button', { name: /Delete Reading List/ }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not repair the reading order')
  })
})
