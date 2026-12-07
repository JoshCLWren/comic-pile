import type { ComicVineHydrationOutcome, MetadataRefreshResponse } from '../../services/api-comicvine'
import { threadsApi } from '../../services/api-threads'
import type { ThreadListResponse, ThreadMaintenanceIssue, ThreadQueryParams } from '../../types'

/** Bounded Queue page size used while scanning the missing-cover filter. */
export const MISSING_COVER_SCAN_PAGE_SIZE = 50

/** How many times one issue retries a transient provider failure. */
export const DEFAULT_MAX_REFRESH_ATTEMPTS = 3

/** Provider-requested pause fallback when ComicVine omits `retry_after_seconds`. */
const DEFAULT_RATE_LIMIT_SECONDS = 5

export type BulkCoverRepairStatus =
  | 'idle'
  | 'running'
  | 'complete'
  | 'cancelled'
  | 'stopped'
  | 'failed'

export interface BulkCoverRepairProgress {
  status: BulkCoverRepairStatus
  /** Queue filter pass currently being refreshed. */
  pass: number
  /** Provider refresh calls issued so far, including retries. */
  attempts: number
  /** Confirmed issues that left the missing-cover filter after a refresh. */
  repaired: number
  /** Issues refreshed successfully that still have no provider cover. */
  withoutCover: number
  /** Issues that could not be refreshed within the retry budget. */
  failed: number
  /** Actionable issues still present in the newest filter pass. */
  remaining: number
  /** Seconds we are waiting on a ComicVine rate limit, or null. */
  waitingForSeconds: number | null
  message: string | null
}

export interface BulkCoverRepairDeps {
  /** Reads every page of the missing-cover Queue filter for one pass. */
  fetchPass: () => Promise<ThreadMaintenanceIssue[]>
  /** Refreshes one confirmed issue's provider metadata. */
  refreshIssue: (issueId: number) => Promise<MetadataRefreshResponse>
  /** Reconciles Queue/issue caches after a pass so covers appear. */
  invalidate: () => Promise<void>
  /** Async cancellation; checked between issues and after every provider wait. */
  signal: AbortSignal
  onProgress: (progress: BulkCoverRepairProgress) => void
  /** Retries per issue for transient provider failures. Defaults to 3. */
  maxAttempts?: number
  /** Injected provider wait, so tests can resolve it deterministically. */
  sleep?: (milliseconds: number, signal: AbortSignal) => Promise<void>
}

type RefreshOutcome = 'success' | 'terminal' | 'failed' | 'stopped' | 'cancelled'

const RETRYABLE_OUTCOMES: ReadonlySet<ComicVineHydrationOutcome> = new Set([
  'provider_unavailable',
  'timeout',
  'invalid_response',
  'persist_failed',
])

/**
 * Keep only the issues a bulk repair can act on: a confirmed provider identity
 * without a stored cover. Unmapped issues need a real mapping first, and an
 * already-covered issue must never consume a provider request.
 */
export function actionableMissingCoverIssues(
  issues: readonly ThreadMaintenanceIssue[],
): ThreadMaintenanceIssue[] {
  const seen = new Set<number>()
  const actionable: ThreadMaintenanceIssue[] = []
  for (const issue of issues) {
    if (!issue.has_confirmed_identity) continue
    if (issue.cover_image_url != null) continue
    if (seen.has(issue.issue_id)) continue
    seen.add(issue.issue_id)
    actionable.push(issue)
  }
  return actionable
}

type ThreadListPageLoader = (
  params?: ThreadQueryParams,
  pageToken?: string | null,
) => Promise<ThreadListResponse>

/**
 * Read the whole `missing_cover` Queue filter, following its cursor to the last
 * page. Each series row carries at most 50 affected issues (`#6204`), so the
 * caller repeats a pass after repairs to reveal the next bounded window.
 */
export async function fetchMissingCoverIssues(
  list: ThreadListPageLoader = threadsApi.list,
): Promise<ThreadMaintenanceIssue[]> {
  const issues: ThreadMaintenanceIssue[] = []
  let pageToken: string | null = null
  do {
    const page = await list(
      { browse: 'missing_cover', sort: 'position', page_size: MISSING_COVER_SCAN_PAGE_SIZE },
      pageToken,
    )
    for (const thread of page.threads ?? []) {
      issues.push(...(thread.maintenance?.affected_issues ?? []))
    }
    pageToken = page.next_page_token ?? null
  } while (pageToken)
  return issues
}

function abortableSleep(milliseconds: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve()
      return
    }
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort)
      resolve()
    }, milliseconds)
    const onAbort = () => {
      clearTimeout(timer)
      resolve()
    }
    signal.addEventListener('abort', onAbort, { once: true })
  })
}

function completionMessage(repaired: number, withoutCover: number, failed: number): string {
  if (repaired === 0 && withoutCover === 0 && failed === 0) {
    return 'No confirmed comics were missing a cover.'
  }
  const parts: string[] = [
    repaired > 0
      ? `Repaired ${repaired} cover${repaired === 1 ? '' : 's'}.`
      : 'No new covers were stored.',
  ]
  if (withoutCover > 0) {
    parts.push(
      `${withoutCover} confirmed issue${withoutCover === 1 ? '' : 's'} still had no ComicVine art and ${
        withoutCover === 1 ? 'was' : 'were'
      } skipped.`,
    )
  }
  if (failed > 0) {
    parts.push(
      `${failed} issue${failed === 1 ? '' : 's'} could not be refreshed and will need another run.`,
    )
  }
  return parts.join(' ')
}

/**
 * Drive a bounded, browser-owned cover repair across the Queue's missing-cover
 * filter.
 *
 * One pass reads the whole filter, refreshes each actionable confirmed issue
 * sequentially, reconciles caches, then reads the filter again. Issues the
 * provider cannot illustrate (a successful refresh that still has no cover) are
 * remembered and skipped, so the loop always terminates. A provider that is not
 * configured stops the entire run immediately instead of repeating an
 * impossible request for every issue.
 */
export async function runBulkCoverRepair(
  deps: BulkCoverRepairDeps,
): Promise<BulkCoverRepairProgress> {
  const maxAttempts = Math.max(1, deps.maxAttempts ?? DEFAULT_MAX_REFRESH_ATTEMPTS)
  const sleep = deps.sleep ?? abortableSleep
  const skipped = new Set<number>()
  const exhausted = new Set<number>()
  let pass = 0
  let attempts = 0
  let repaired = 0
  let withoutCover = 0
  let failed = 0
  let remaining = 0
  let waitingForSeconds: number | null = null
  let message: string | null = null

  const emit = (
    status: BulkCoverRepairStatus,
    overrides: Partial<BulkCoverRepairProgress> = {},
  ): BulkCoverRepairProgress => {
    const progress: BulkCoverRepairProgress = {
      status,
      pass,
      attempts,
      repaired,
      withoutCover,
      failed,
      remaining,
      waitingForSeconds,
      message,
      ...overrides,
    }
    deps.onProgress(progress)
    return progress
  }

  if (deps.signal.aborted) {
    return emit('cancelled', { message: 'Cover repair cancelled.' })
  }

  let issues: ThreadMaintenanceIssue[]
  try {
    issues = await deps.fetchPass()
  } catch {
    return emit('failed', { message: 'Could not read the missing-cover Queue. Try again.' })
  }
  if (deps.signal.aborted) {
    return emit('cancelled', { message: 'Cover repair cancelled.' })
  }

  let actionable = actionableMissingCoverIssues(issues)
  const pendingQueue = () =>
    actionable.filter((issue) => !skipped.has(issue.issue_id) && !exhausted.has(issue.issue_id))
  remaining = pendingQueue().length
  emit('running')

  const refreshOne = async (issueId: number): Promise<RefreshOutcome> => {
    let retryableFailures = 0
    let rateLimitWaits = 0

    while (true) {
      if (deps.signal.aborted) return 'cancelled'
      attempts += 1
      emit('running')

      let result: MetadataRefreshResponse | null = null
      try {
        result = await deps.refreshIssue(issueId)
      } catch {
        result = null
      }
      if (deps.signal.aborted) return 'cancelled'

      if (result == null) {
        retryableFailures += 1
        if (retryableFailures >= maxAttempts) {
          exhausted.add(issueId)
          return 'failed'
        }
        continue
      }

      if (result.outcome === 'provider_not_configured') return 'stopped'

      if (result.outcome === 'rate_limited') {
        rateLimitWaits += 1
        if (rateLimitWaits > maxAttempts) {
          exhausted.add(issueId)
          return 'failed'
        }
        const seconds =
          result.retry_after_seconds != null && result.retry_after_seconds > 0
            ? result.retry_after_seconds
            : DEFAULT_RATE_LIMIT_SECONDS
        waitingForSeconds = seconds
        emit('running')
        await sleep(seconds * 1000, deps.signal)
        waitingForSeconds = null
        if (deps.signal.aborted) return 'cancelled'
        emit('running')
        continue
      }

      if (RETRYABLE_OUTCOMES.has(result.outcome)) {
        retryableFailures += 1
        if (retryableFailures >= maxAttempts) {
          exhausted.add(issueId)
          return 'failed'
        }
        continue
      }

      if (result.outcome === 'not_confirmed') {
        skipped.add(issueId)
        return 'terminal'
      }

      return 'success'
    }
  }

  while (true) {
    if (deps.signal.aborted) {
      return emit('cancelled', { message: 'Cover repair cancelled.' })
    }

    const queue = pendingQueue()
    if (queue.length === 0) {
      message = completionMessage(repaired, withoutCover, failed)
      return emit('complete')
    }

    pass += 1
    message = null
    emit('running')

    const refreshed = new Set<number>()
    const failedThisPass = new Set<number>()

    for (const issue of queue) {
      if (deps.signal.aborted) {
        return emit('cancelled', { message: 'Cover repair cancelled.' })
      }
      const outcome = await refreshOne(issue.issue_id)
      if (outcome === 'cancelled') {
        return emit('cancelled', { message: 'Cover repair cancelled.' })
      }
      if (outcome === 'stopped') {
        waitingForSeconds = null
        return emit('stopped', {
          message:
            'ComicVine is not configured on this server, so cover repair stopped.',
        })
      }
      if (outcome === 'success') {
        refreshed.add(issue.issue_id)
      } else if (outcome === 'terminal') {
        failed += 1
      } else if (outcome === 'failed') {
        failed += 1
        failedThisPass.add(issue.issue_id)
      }
    }

    if (deps.signal.aborted) {
      return emit('cancelled', { message: 'Cover repair cancelled.' })
    }

    try {
      await deps.invalidate()
    } catch {
      // Cache reconciliation is best-effort; the stored provider result is what
      // the next filter read observes.
    }
    if (deps.signal.aborted) {
      return emit('cancelled', { message: 'Cover repair cancelled.' })
    }

    let nextIssues: ThreadMaintenanceIssue[]
    try {
      nextIssues = await deps.fetchPass()
    } catch {
      return emit('failed', {
        message: 'Could not re-read the missing-cover Queue. Run the repair again to continue.',
      })
    }
    if (deps.signal.aborted) {
      return emit('cancelled', { message: 'Cover repair cancelled.' })
    }

    actionable = actionableMissingCoverIssues(nextIssues)
    const nextIds = new Set(actionable.map((issue) => issue.issue_id))

    for (const issueId of refreshed) {
      if (nextIds.has(issueId)) {
        // The provider answered successfully but still has no usable cover, so a
        // later pass would repeat the same doomed request.
        skipped.add(issueId)
        withoutCover += 1
      } else {
        repaired += 1
      }
    }
    for (const issueId of failedThisPass) {
      if (!nextIds.has(issueId)) {
        repaired += 1
        failed = Math.max(0, failed - 1)
      }
    }

    remaining = pendingQueue().length
    message = null
    emit('running')
  }
}
