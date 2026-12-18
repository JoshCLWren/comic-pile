import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueueBulkMapSeriesDialog from '../components/QueueBulkMapSeriesDialog'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { SeriesMappingCommitResponse, SeriesMappingPreviewResponse } from '../services/api-series-mapping'

type PreviewResponder = (body: { origin_issue_id: number }) => LedgerResponse | Promise<LedgerResponse>
type CommitResponder = (body: { idempotency_key: string; approved_row_ids: string[] }) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let previewResponder: PreviewResponder
let commitResponder: CommitResponder

function availablePreview(originIssueId: number): SeriesMappingPreviewResponse {
  return {
    preview_token: 'tok',
    scope: { status: 'available', scope_key: 'k', origin_issue_id: originIssueId, series_label: 'Series', basis: 'b' },
    provider_series: null,
    counts: { already_confirmed: 0, safe_exact_match: 1, needs_review_ambiguous: 0, needs_review_conflict: 0, unresolved: 0, excluded_special: 0 },
    rows: [{
      row_id: `issue:${originIssueId}`,
      issue_id: originIssueId,
      issue_number: '1',
      title: 'Series #1',
      classification: 'safe_exact_match',
      thread_id: 1,
      thread_title: 'Series',
      current_mapping_status: null,
      proposed_mapping: true,
      default_selected: true,
      metadata_refresh_required: false,
      reason: null,
    }],
    issued_at: 1,
    expires_at: null,
  }
}

beforeEach(() => {
  previewResponder = (body) => ({ data: availablePreview(body.origin_issue_id) })
  commitResponder = (body) => ({
    data: {
      idempotency_key: body.idempotency_key,
      confirmed_issue_ids: body.approved_row_ids.map((rowId) => Number(rowId.replace('issue:', ''))),
      already_confirmed_issue_ids: [],
      needs_review_issue_ids: [],
      hydration_queued_issue_ids: [],
      series_mapping: { provider: 'comicvine', external_id: '42', status: 'confirmed', evidence_source: 'test' },
    } satisfies SeriesMappingCommitResponse,
  })
  const handlers: HandlerMap = {
    'GET /api/v2/comicvine/search/series': (request) => {
      const q = request.query.q?.[0] ?? ''
      return {
        data: {
          query: q,
          results: [{
            comicvine_volume_id: 42, name: q, publisher: 'DC', start_year: 2011,
            issue_count: 12, site_detail_url: null, image_url: null,
          }],
          total_available: 1, offset: 0, limit: 20, has_more: false, next_offset: null,
        },
      }
    },
    'POST /api/v2/seriesMappings:preview': (request) => previewResponder(jsonBody(request)),
    'POST /api/v2/series-mapping-commits': (request) => commitResponder(jsonBody(request)),
  }
  for (const threadId of [1, 2, 3, 4]) {
    handlers[`GET /api/v2/threads/${threadId}/issues`] = () => ({
      data: {
        issues: [{ id: threadId * 10, thread_id: threadId, issue_number: '1', status: 'unread' }],
        total_count: 1, page_size: 100, next_page_token: null,
      },
    })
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

async function completeCurrent() {
  const user = userEvent.setup()
  fireEvent.click(await screen.findByTestId('queue-map-series-result'))
  await user.click(await screen.findByTestId('queue-map-series-approve'))
}

async function skipCurrent() {
  const user = userEvent.setup()
  await user.click(await screen.findByTestId('queue-map-series-skip'))
}

async function failCurrent() {
  const user = userEvent.setup()
  fireEvent.click(await screen.findByTestId('queue-map-series-result'))
  await user.click(await screen.findByTestId('queue-map-series-skip'))
}

async function failUnknownCurrent() {
  const user = userEvent.setup()
  fireEvent.click(await screen.findByTestId('queue-map-series-result'))
  await user.click(await screen.findByTestId('queue-map-series-approve'))
  await user.click(await screen.findByRole('button', { name: 'Could not confirm — leave for review' }, { timeout: 30_000 }))
}

async function finishBatch() {
  const user = userEvent.setup()
  await user.click(await screen.findByTestId('queue-map-series-finish-batch'))
}

async function cancelCurrent() {
  const user = userEvent.setup()
  const dismiss = screen.queryByTestId('queue-map-series-dismiss')
  await user.click(dismiss ?? await screen.findByRole('button', { name: 'Close modal' }))
}

interface DialogOverrides {
  isOpen?: boolean
  isScopeLoading?: boolean
  scopeSeriesCount?: number
  isScopeIncomplete?: boolean
  threadIds?: number[]
  threadTitles?: string[]
  onClose?: () => void
  onMapped?: (confirmedIssueIds: number[]) => void
  onBatchCaptured?: () => void
}

function renderBulkDialog(overrides: DialogOverrides = {}) {
  const props: ComponentProps<typeof QueueBulkMapSeriesDialog> = {
    isOpen: overrides.isOpen ?? true,
    threadIds: overrides.threadIds ?? [1, 2],
    threadTitles: overrides.threadTitles ?? ['Batman', 'Superman'],
    onClose: overrides.onClose ?? vi.fn(),
  }
  if (overrides.isScopeLoading !== undefined) {
    props.isScopeLoading = overrides.isScopeLoading
  }
  if (overrides.scopeSeriesCount !== undefined) {
    props.scopeSeriesCount = overrides.scopeSeriesCount
  }
  if (overrides.isScopeIncomplete !== undefined) {
    props.isScopeIncomplete = overrides.isScopeIncomplete
  }
  if (overrides.onMapped) {
    props.onMapped = overrides.onMapped
  }
  if (overrides.onBatchCaptured) {
    props.onBatchCaptured = overrides.onBatchCaptured
  }
  const view = render(<QueueBulkMapSeriesDialog {...props} />)
  return { props, view }
}
describe('QueueBulkMapSeriesDialog', () => {
  it('opens the shared mapping dialog for the first series', () => {
    renderBulkDialog()

    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Batman')
    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 1 of 2')
  })
  it('steps through the remaining series after each commit', async () => {
    renderBulkDialog()

    await completeCurrent()

    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')
    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 2 of 2')
  })
  it('reports each series by name with its own outcome', async () => {
    renderBulkDialog()

    await completeCurrent()
    await completeCurrent()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    const rows = results.querySelectorAll('[data-testid="queue-bulk-map-series-result-row"]')
    expect(rows).toHaveLength(2)
    expect(rows[0]).toHaveAttribute('data-outcome', 'mapped')
    expect(rows[0]).toHaveTextContent('Batman')
    expect(rows[1]).toHaveAttribute('data-outcome', 'mapped')
    expect(rows[1]).toHaveTextContent('Superman')
    expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()
  })
  it('counts mapped, skipped, and failed series separately', async () => {
    previewResponder = (body) => body.origin_issue_id === 20
      ? { data: { ...availablePreview(body.origin_issue_id), scope: { status: 'unavailable', scope_key: null, origin_issue_id: body.origin_issue_id, series_label: null, basis: 'unavailable' } } }
      : { data: availablePreview(body.origin_issue_id) }
    renderBulkDialog({ threadIds: [1, 2, 3], threadTitles: ['Batman', 'Superman', 'Saga'] })

    await skipCurrent()
    await failCurrent()
    await completeCurrent()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    expect(results.querySelector('[data-testid="queue-bulk-map-series-count-mapped"]')).toHaveAttribute(
      'data-count',
      '1',
    )
    expect(
      results.querySelector('[data-testid="queue-bulk-map-series-count-skipped"]'),
    ).toHaveAttribute('data-count', '1')
    expect(results.querySelector('[data-testid="queue-bulk-map-series-count-failed"]')).toHaveAttribute(
      'data-count',
      '1',
    )
    expect(results).toHaveTextContent('1 issue confirmed across this run.')
  })
  it('names the reason a series failed', async () => {
    previewResponder = (body) => body.origin_issue_id === 10
      ? { data: { ...availablePreview(body.origin_issue_id), scope: { status: 'unavailable', scope_key: null, origin_issue_id: body.origin_issue_id, series_label: null, basis: 'unavailable' } } }
      : { data: availablePreview(body.origin_issue_id) }
    renderBulkDialog()

    await failCurrent()
    await completeCurrent()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    const failedRow = results.querySelector('[data-outcome="failed"]')
    expect(failedRow).toHaveTextContent('Batman')
    expect(failedRow).toHaveTextContent('no safe mapping scope was available')
  })
  it('marks an unconfirmed commit outcome as needing review instead of failed', async () => {
    renderBulkDialog()

    // A lost response may hide an already-committed mapping (issue #3776), so
    // the results must not claim the save failed.
    let commitAttempts = 0
    commitResponder = (body) => {
      commitAttempts += 1
      // First approve plus its three indeterminate retries all lose the response;
      // the next series' commit succeeds.
      if (commitAttempts <= 4) {
        throw Object.assign(new Error('Network Error'), { isAxiosError: true, code: 'ERR_NETWORK', response: undefined })
      }
      return {
        data: {
          idempotency_key: body.idempotency_key,
          confirmed_issue_ids: body.approved_row_ids.map((rowId) => Number(rowId.replace('issue:', ''))),
          already_confirmed_issue_ids: [],
          needs_review_issue_ids: [],
          hydration_queued_issue_ids: [],
          series_mapping: { provider: 'comicvine', external_id: '42', status: 'confirmed', evidence_source: 'test' },
        },
      }
    }
    await failUnknownCurrent()
    await completeCurrent()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    const rows = results.querySelectorAll('[data-testid="queue-bulk-map-series-result-row"]')
    expect(rows[0]).toHaveAttribute('data-outcome', 'skipped')
    expect(rows[0]).toHaveTextContent('Batman')
    expect(rows[0]).toHaveTextContent('the save result could not be confirmed')
    expect(
      results.querySelector('[data-testid="queue-bulk-map-series-count-skipped"]'),
    ).toHaveAttribute('data-count', '1')
    expect(
      results.querySelector('[data-testid="queue-bulk-map-series-count-failed"]'),
    ).toHaveAttribute('data-count', '0')
  })
  it('tells the host when the run batch is fixed so preparation stops', async () => {
    const onBatchCaptured = vi.fn()
    const { view } = renderBulkDialog({ onBatchCaptured, onClose: vi.fn() })

    // The fresh batch is fixed as soon as the dialog opens.
    expect(onBatchCaptured).toHaveBeenCalledTimes(1)

    await completeCurrent()
    await cancelCurrent()
    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen={false}
        threadIds={[1, 2]}
        threadTitles={['Batman', 'Superman']}
        onClose={vi.fn()}
        onBatchCaptured={onBatchCaptured}
      />,
    )
    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen
        threadIds={[1, 2]}
        threadTitles={['Batman', 'Superman']}
        onClose={vi.fn()}
        onBatchCaptured={onBatchCaptured}
      />,
    )

    // Resuming the saved batch settles the scope too, so the host does not
    // restart the drain beneath the resumed mapping dialog.
    expect(onBatchCaptured).toHaveBeenCalledTimes(2)
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')
  })
  it('records a skipped series and still advances', async () => {
    renderBulkDialog()

    await skipCurrent()
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')

    await completeCurrent()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    expect(
      results.querySelector('[data-testid="queue-bulk-map-series-count-mapped"]'),
    ).toHaveAttribute('data-count', '1')
    expect(
      results.querySelector('[data-testid="queue-bulk-map-series-count-skipped"]'),
    ).toHaveAttribute('data-count', '1')
    const rows = results.querySelectorAll('[data-testid="queue-bulk-map-series-result-row"]')
    expect(rows[0]).toHaveAttribute('data-outcome', 'skipped')
    expect(rows[1]).toHaveAttribute('data-outcome', 'mapped')
  })
  it('shows the batch position and running counts on every step', async () => {
    renderBulkDialog({ threadIds: [1, 2, 3], threadTitles: ['Batman', 'Superman', 'Saga'] })

    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 1 of 3')
    expect(screen.getByTestId('queue-map-series-batch-counts')).toHaveTextContent('0 mapped · 0 skipped · 0 failed')

    await skipCurrent()

    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 2 of 3')
    expect(screen.getByTestId('queue-map-series-batch-counts')).toHaveTextContent('0 mapped · 1 skipped · 0 failed')
  })
  it('reaches the results screen from a long batch without processing every series', async () => {
    const onMapped = vi.fn()
    renderBulkDialog({
      threadIds: [1, 2, 3],
      threadTitles: ['Batman', 'Superman', 'Saga'],
      onMapped,
    })

    await completeCurrent()
    await finishBatch()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    expect(screen.getByTestId('queue-bulk-map-series-done')).toHaveClass('text-[var(--theme-primary-action-text)]')
    expect(results).toHaveTextContent('Reviewed 1 of 3 series.')
    const rows = results.querySelectorAll('[data-testid="queue-bulk-map-series-result-row"]')
    expect(rows).toHaveLength(3)
    expect(rows[1]).toHaveAttribute('data-outcome', 'pending')
    expect(rows[2]).toHaveAttribute('data-outcome', 'pending')
    expect(onMapped).toHaveBeenCalledWith([10])
  })
  it('continues an early-finished run at the first unreviewed series', async () => {
    renderBulkDialog({ threadIds: [1, 2, 3], threadTitles: ['Batman', 'Superman', 'Saga'] })

    await completeCurrent()
    await finishBatch()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    fireEvent.click(results.querySelector('[data-testid="queue-bulk-map-series-continue"]')!)

    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')
    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 2 of 3')
  })
  it('waits for the whole queue scope before capturing the batch', () => {
    const { view } = renderBulkDialog({
      isScopeLoading: true,
      scopeSeriesCount: 3,
      threadIds: [1],
      threadTitles: ['Batman'],
    })

    expect(screen.getByTestId('queue-bulk-map-series-preparing')).toHaveTextContent(
      '3 series found so far',
    )
    // Nothing is stepped through until every queue page has been read, so the
    // batch cannot silently omit unmapped series the reader never scrolled to.
    expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()

    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen
        isScopeLoading={false}
        threadIds={[1, 2, 3]}
        threadTitles={['Batman', 'Superman', 'Saga']}
        onClose={vi.fn()}
      />,
    )

    expect(screen.queryByTestId('queue-bulk-map-series-preparing')).not.toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 1 of 3')
  })
  it('explains a batch captured from an incomplete queue scope', async () => {
    renderBulkDialog({
      threadIds: [1, 2],
      isScopeIncomplete: true,
    })

    await completeCurrent()
    await completeCurrent()

    const results = await screen.findByTestId('queue-bulk-map-series-results')
    expect(results).toHaveTextContent('Part of the queue could not be loaded')
  })
  it('preserves the incomplete-batch warning through mapping and prop refresh (regression for #4125)', async () => {
    const { view } = renderBulkDialog({
      threadIds: [1, 2],
      isScopeIncomplete: true,
    })
    // Warning must appear once the batch opens to mapping
    await vi.waitFor(() => {
      expect(screen.getByTestId('queue-map-series-incomplete-warning')).toBeVisible()
      expect(screen.getByTestId('queue-map-series-incomplete-warning')).toHaveTextContent('Part of the queue could not be loaded')
    })
    // A refreshed queue can clear the incomplete flag and replace the visible
    // threads. Neither change can erase the warning or mutate the saved batch.
    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen
        threadIds={[3, 4]}
        threadTitles={['Flash', 'Green Lantern']}
        isScopeIncomplete={false}
        onClose={vi.fn()}
      />,
    )
    expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent('Series 1 of 2')
    expect(screen.getByTestId('queue-map-series-incomplete-warning')).toBeVisible()
    expect(screen.getByTestId('queue-map-series-incomplete-warning')).toHaveTextContent('Part of the queue could not be loaded')
  })
  it('reports a preserved batch to the host while a run is saved', async () => {
    const onBatchPendingChange = vi.fn()
    render(<QueueBulkMapSeriesDialog isOpen threadIds={[1]} threadTitles={['Batman']} onClose={vi.fn()} onBatchPendingChange={onBatchPendingChange} />)

    await vi.waitFor(() => expect(onBatchPendingChange).toHaveBeenLastCalledWith(true))

    await completeCurrent()

    await vi.waitFor(() => expect(onBatchPendingChange).toHaveBeenLastCalledWith(false))
  })
  it('keeps batch progress when the queue props change identity', async () => {
    const { props, view } = renderBulkDialog()

    await completeCurrent()
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')

    // A successful commit refreshes the Queue, which hands back new array
    // instances. Progress must survive that without restarting the batch.
    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen
        threadIds={[2]}
        threadTitles={['Superman']}
        onClose={props.onClose}
      />,
    )

    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')
  })
  it('preserves progress when cancelled and resumes on reopen', async () => {
    const onClose = vi.fn()
    const { view } = renderBulkDialog({ onClose })

    await completeCurrent()
    await cancelCurrent()
    expect(onClose).toHaveBeenCalledTimes(1)

    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen={false}
        threadIds={[1, 2]}
        threadTitles={['Batman', 'Superman']}
        onClose={onClose}
      />,
    )
    view.rerender(
      <QueueBulkMapSeriesDialog
        isOpen
        threadIds={[1, 2]}
        threadTitles={['Batman', 'Superman']}
        onClose={onClose}
      />,
    )

    // Resumes at the first unprocessed series instead of restarting at Batman.
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Superman')
  })
})
