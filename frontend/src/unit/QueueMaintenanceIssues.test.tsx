import userEvent from '@testing-library/user-event'
import { render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import QueueMaintenanceIssues from '../pages/QueuePage/QueueMaintenanceIssues'
import { comicVineApi, type MetadataRefreshResponse } from '../services/api-comicvine'
import type { ThreadMaintenanceIssue, ThreadMaintenanceSummary } from '../types'

vi.mock('../components/ComicIssueMappingAction', () => ({
  default: ({ issueId, issueNumber }: { issueId: number; issueNumber: string }) => (
    <button type="button" data-testid={`map-issue-${issueId}`}>
      Map #{issueNumber}
    </button>
  ),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: { refreshMetadata: vi.fn() },
}))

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
    ...overrides,
  }
}

function renderIssues(maintenance: ThreadMaintenanceSummary) {
  return render(
    <QueueMaintenanceIssues threadTitle={THREAD_TITLE} maintenance={maintenance} />,
  )
}

beforeEach(() => {
  vi.mocked(comicVineApi.refreshMetadata).mockReset()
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

  it('summarises counts, flags read issues and offers the matching direct action', () => {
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
    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent('1 unmapped')
    expect(
      screen.getByTestId('queue-maintenance-issues'),
    ).toHaveTextContent('1 mapped without art')
    expect(screen.getByText('Read')).toBeInTheDocument()
    expect(screen.getByText('Not mapped to ComicVine yet')).toBeInTheDocument()
    expect(screen.getByText('Mapped, but no usable cover is stored')).toBeInTheDocument()
    expect(screen.getByTestId('map-issue-41')).toHaveTextContent('Map #3')
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
    expect(screen.getByTestId('queue-maintenance-limit')).toHaveTextContent(
      `Showing the first 2 matching issues for ${THREAD_TITLE}.`,
    )
  })

  it('uses the singular label and omits zero-value count fragments', () => {
    renderIssues(maintenanceSummary({ unmapped_issue_count: 0 }))

    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent('1 matching issue')
    expect(screen.queryByText(/unmapped/)).not.toBeInTheDocument()
    expect(screen.queryByTestId('queue-maintenance-limit')).not.toBeInTheDocument()
  })

  it('marks an in-flight refresh and ignores a second click until it settles', async () => {
    const user = userEvent.setup()
    let resolveRefresh!: (value: MetadataRefreshResponse) => void
    vi.mocked(comicVineApi.refreshMetadata).mockReturnValueOnce(
      new Promise<MetadataRefreshResponse>((resolve) => {
        resolveRefresh = resolve
      }),
    )
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))
    expect(screen.getByRole('button', { name: 'Refreshing…' })).toBeDisabled()

    await user.click(screen.getByRole('button', { name: 'Refreshing…' }))
    expect(comicVineApi.refreshMetadata).toHaveBeenCalledTimes(1)

    resolveRefresh(refreshResult('complete'))
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /Retry cover|Refreshing/ })).not.toBeInTheDocument(),
    )
    expect(screen.getByRole('status')).toHaveTextContent(/provider has no usable cover/)
  })

  it('reports an unchanged metadata state without offering another retry', async () => {
    const user = userEvent.setup()
    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValueOnce(
      refreshResult('complete', { refreshed: false }),
    )
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/no new cover was added/),
    )
    expect(screen.queryByRole('button', { name: 'Retry cover' })).not.toBeInTheDocument()
  })

  it.each([
    ['no_credits', /listed no creator credits/],
    ['not_confirmed', /no longer has a confirmed ComicVine identity/],
    ['provider_not_configured', /not configured here/],
  ] as const)('treats %s as a terminal outcome', async (outcome, expected) => {
    const user = userEvent.setup()
    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValueOnce(refreshResult(outcome))
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(expected))
    expect(screen.queryByRole('button', { name: 'Retry cover' })).not.toBeInTheDocument()
  })

  it.each([
    ['rate_limited', /wait 45s before retrying/],
    ['timeout', /timed out/],
    ['provider_unavailable', /unavailable right now/],
    ['invalid_response', /metadata we could not use/],
    ['persist_failed', /could not be saved/],
  ] as const)('keeps a retry for the retryable %s outcome', async (outcome, expected) => {
    const user = userEvent.setup()
    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValueOnce(
      refreshResult(outcome, { retry_after_seconds: 45 }),
    )
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(expected))
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })

  it('falls back to generic throttling copy when the provider omits a delay', async () => {
    const user = userEvent.setup()
    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValueOnce(refreshResult('rate_limited'))
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/asked us to wait before retrying/),
    )
  })

  it('surfaces a transport failure as a retryable error', async () => {
    const user = userEvent.setup()
    vi.mocked(comicVineApi.refreshMetadata).mockRejectedValueOnce(new Error('network down'))
    renderIssues(maintenanceSummary())

    await user.click(screen.getByRole('button', { name: 'Retry cover' }))

    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/Check your connection and retry/),
    )
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })
})
