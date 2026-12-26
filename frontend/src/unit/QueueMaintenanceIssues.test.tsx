import userEvent from '@testing-library/user-event'
import { cleanup, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueueMaintenanceIssues from '../pages/QueuePage/QueueMaintenanceIssues'
import type { MetadataRefreshResponse } from '../services/api-comicvine'
import type { ThreadMaintenanceIssue, ThreadMaintenanceSummary } from '../types'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type RefreshResponder = () => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let refreshResponder: RefreshResponder

function refreshCalls() { return transport.calls('POST /api/v2/comicvine/issues/42/metadata:refresh') }

const THREAD_TITLE = 'Stormwatch Vol. 1'

function maintenanceIssue(
  overrides: Partial<ThreadMaintenanceIssue> = {},
): ThreadMaintenanceIssue {
  return {
    issue_id: 42,
    issue_number: '4',
    status: 'unread',
    has_confirmed_identity: true,
    cover_image_url: null,
    ...overrides,
  }
}

function maintenanceSummary(
  overrides: Partial<ThreadMaintenanceSummary> = {},
): ThreadMaintenanceSummary {
  return {
    unmapped_issue_count: 0,
    mapped_missing_cover_count: 1,
    missing_cover_issue_count: 1,
    affected_issue_count: 1,
    affected_issues: [maintenanceIssue()],
    affected_issue_limit_reached: false,
    ...overrides,
  }
}

function refreshResult(
  outcome: MetadataRefreshResponse['outcome'],
  overrides: Partial<MetadataRefreshResponse> = {},
): MetadataRefreshResponse {
  return {
    issue_id: 42,
    refreshed: true,
    outcome,
    retry_after_seconds: null,
    provider_status: null,
    ...overrides,
  }
}

function renderIssues(maintenance: ThreadMaintenanceSummary) {
  return render(
    <QueueMaintenanceIssues threadTitle={THREAD_TITLE} maintenance={maintenance} />,
  )
}

beforeEach(() => {
  refreshResponder = () => ({ data: refreshResult('complete') })
  const identityFor = (issueId: number) => ({
    issue_id: issueId,
    thread_id: 7,
    thread_title: THREAD_TITLE,
    has_confirmed_identity: issueId === 42,
    comicvine_issue_id: issueId === 42 ? '36956' : null,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: false,
  })
  const handlers: HandlerMap = {
    'POST /api/v2/comicvine/issues/42/metadata:refresh': () => refreshResponder(),
    'GET /api/v2/comicvine/issues/41/identity': () => ({ data: identityFor(41) }),
    'GET /api/v2/comicvine/issues/42/identity': () => ({ data: identityFor(42) }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('QueueMaintenanceIssues', () => {
  it('renders nothing when the maintenance projection lists no issues', () => {
    const { container } = renderIssues(
      maintenanceSummary({
        affected_issue_count: 0,
        affected_issues: [],
        mapped_missing_cover_count: 0,
      }),
    )

    expect(container).toBeEmptyDOMElement()
  })

  it('summarises counts, flags read issues and offers the matching direct action', async () => {
    renderIssues(
      maintenanceSummary({
        unmapped_issue_count: 1,
        mapped_missing_cover_count: 1,
        missing_cover_issue_count: 2,
        affected_issue_count: 2,
        affected_issues: [
          maintenanceIssue({ issue_id: 41, issue_number: '3', status: 'read', has_confirmed_identity: false }),
          maintenanceIssue(),
        ],
        affected_issue_limit_reached: true,
      }),
    )

    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent('2 matching issues')
    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent('1 not matched')
    expect(
      screen.getByTestId('queue-maintenance-issues'),
    ).toHaveTextContent('1 matched without art')
    expect(screen.getByText('Read')).toBeInTheDocument()
    expect(screen.getByText('Not matched to ComicVine yet')).toBeInTheDocument()
    expect(screen.getByText('Matched to ComicVine, but no usable cover is stored')).toBeInTheDocument()
    // The real mapping action replaces the former stub: its own status and
    // Map control for the exact unmapped issue.
    expect(await screen.findByTestId('comic-mapping-map')).toHaveTextContent('Match')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched')
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
    expect(screen.getByTestId('queue-maintenance-limit')).toHaveTextContent(
      `Showing the first 2 matching issues for ${THREAD_TITLE}.`,
    )
  })

  it('uses the singular label and omits zero-value count fragments', () => {
    renderIssues(maintenanceSummary({ unmapped_issue_count: 0 }))

    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent('1 matching issue')
    expect(screen.queryByText(/not matched/)).not.toBeInTheDocument()
    expect(screen.queryByTestId('queue-maintenance-limit')).not.toBeInTheDocument()
  })

  it('marks an in-flight refresh and ignores a second click until it settles', async () => {
    const user = userEvent.setup()
    let resolveRefresh!: (response: LedgerResponse) => void
    refreshResponder = () => new Promise<LedgerResponse>((resolve) => {
      resolveRefresh = resolve
    })
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))
    expect(screen.getByRole('button', { name: 'Refreshing…' })).toBeDisabled()

    await user.click(screen.getByRole('button', { name: 'Refreshing…' }))
    expect(refreshCalls()).toHaveLength(1)

    resolveRefresh({ data: refreshResult('complete') })
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /Retry cover|Refreshing/ })).not.toBeInTheDocument(),
    )
    expect(screen.getByRole('status')).toHaveTextContent(/provider has no usable cover/)
  })

  it('reports an unchanged metadata state without offering another retry', async () => {
    const user = userEvent.setup()
    refreshResponder = () => ({ data: refreshResult('complete', { refreshed: false }) })
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/no new cover was added/),
    )
    expect(screen.queryByRole('button', { name: 'Retry cover' })).not.toBeInTheDocument()
  })

  it.each([
    ['no_credits', /listed no creator credits/],
    ['not_confirmed', /no longer has a confirmed ComicVine match/],
    ['provider_not_configured', /not configured here/],
  ] as const)('treats %s as a terminal outcome', async (outcome, expected) => {
    const user = userEvent.setup()
    refreshResponder = () => ({ data: refreshResult(outcome) })
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(expected))
    expect(screen.queryByRole('button', { name: 'Retry cover' })).not.toBeInTheDocument()
  })

  it.each([
    ['rate_limited', /wait 45s before retrying/],
    ['timeout', /timed out/],
    ['provider_unavailable', /unavailable right now/],
    ['invalid_response', /comic details we could not use/],
    ['persist_failed', /could not be saved/],
  ] as const)('keeps a retry for the retryable %s outcome', async (outcome, expected) => {
    const user = userEvent.setup()
    refreshResponder = () => ({ data: refreshResult(outcome, { retry_after_seconds: 45 }) })
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(expected))
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })

  it('falls back to generic throttling copy when the provider omits a delay', async () => {
    const user = userEvent.setup()
    refreshResponder = () => ({ data: refreshResult('rate_limited') })
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/asked us to wait before retrying/),
    )
  })

  it('surfaces a transport failure as a retryable error', async () => {
    const user = userEvent.setup()
    refreshResponder = () => { throw new Error('network down') }
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/Check your connection and retry/),
    )
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })
})
