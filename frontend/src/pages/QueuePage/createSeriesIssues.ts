import { issuesApi } from '../../services/api-issues'
import { onSaleDateInputError } from '../../utils/onSaleDate'
import { parseIssueRangeDetailed } from '../../utils/issueParser'

export interface CreateSeriesIssuesInput {
  /** Newly created thread that will own the issues. */
  threadId: number
  /** Reader-entered issue range, e.g. `1`, `1-5` or `Annual 1`. */
  issueRange: string
  /** Leading issues already read from the Add Series form. */
  lastIssueRead: number
  /** Exact `YYYY-MM-DD` on-sale day; only valid when the range is one issue. */
  onSaleDate?: string
}

/**
 * Materialize the issues for a just-created manual series.
 *
 * A simple `1-N` range keeps the historical migration path (create every row
 * and mark the leading read count in one flow). A range that carries an
 * on-sale date must use the per-issue create contract instead:
 * `POST /v2/threads/{thread_id}/issues` accepts `on_sale_date` only when it
 * creates exactly one issue, because stamping one date on a batch would
 * fabricate availability for every row (#6656). The date is therefore refused
 * for multi-issue ranges here before any request is sent.
 */
export async function createSeriesIssues({
  threadId,
  issueRange,
  lastIssueRead,
  onSaleDate,
}: CreateSeriesIssuesInput): Promise<void> {
  const range = issueRange.trim()
  const parsedCount = parseIssueRangeDetailed(range).total
  const date = onSaleDate?.trim() || undefined
  const dateError = onSaleDateInputError(date ?? '')
  if (dateError) throw new Error(dateError)
  if (date && parsedCount !== 1) {
    throw new Error('An on-sale date can only be set when adding exactly one issue.')
  }

  const rangeMatch = range.match(/^(\d+)-(\d+)$/)
  const isSimpleRange = Boolean(rangeMatch) && Number(rangeMatch![1]) === 1

  if (isSimpleRange && !date) {
    const lastRead = Math.max(0, Math.min(lastIssueRead, parsedCount))
    await issuesApi.migrateThread(threadId, lastRead, parsedCount)
    return
  }

  const created = date
    ? await issuesApi.create(threadId, range, { on_sale_date: date })
    : await issuesApi.create(threadId, range)
  const lastRead = Math.max(0, Math.min(lastIssueRead, created.issues.length))
  if (lastRead > 0 && created.issues.length > 0) {
    await issuesApi.bulkMarkRead(created.issues.slice(0, lastRead).map((issue) => issue.id))
  }
}
