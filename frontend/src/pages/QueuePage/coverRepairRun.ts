import type { MetadataRefreshResponse } from '../../services/api-comicvine'

/** One confirmed issue the scan found without a persisted cover. */
export interface CoverRepairCandidate {
  issueId: number
  label: string
}

/** One read of the server's missing-cover projection. */
export interface CoverRepairScan {
  candidates: CoverRepairCandidate[]
  /** Server total of confirmed issues still without a cover (not capped per series). */
  mappedMissingTotal: number
  /** False when the series walk stopped early (page cap or repeated cursor). */
  complete: boolean
}

export type CoverRepairPhase = 'scanning' | 'refreshing' | 'waiting'

export interface CoverRepairProgress {
  phase: CoverRepairPhase
  pass: number
  refreshed: number
  failed: number
  skipped: number
  /** Candidates still queued in the current pass, including the current one. */
  remaining: number
  current: string | null
  /** Seconds the run is pausing for, when `phase` is `waiting`. */
  waitSeconds: number | null
}

export type CoverRepairStatus = 'done' | 'cancelled' | 'stopped'

export interface CoverRepairSummary {
  status: CoverRepairStatus
  refreshed: number
  failed: number
  skipped: number
  /** Refreshed issues the last scan still lists without a cover (ComicVine has no art). */
  stillMissing: number | null
  /**
   * Confirmed issues without a cover the scan never listed: the server returns at
   * most 50 rows per series, so these sit past that cap and were not tried.
   */
  unreached: number | null
  /** True when a scan could not walk every series page, so counts may be low. */
  scanIncomplete: boolean
  message: string | null
}

export interface CoverRepairDeps {
  scan: () => Promise<CoverRepairScan>
  refresh: (issueId: number) => Promise<MetadataRefreshResponse>
  /** Resolves after `ms`, or early when `signal` aborts. */
  sleep: (ms: number, signal: AbortSignal) => Promise<void>
  onProgress: (progress: CoverRepairProgress) => void
  /** Runs after every pass so visible Queue rows and cards re-read refreshed covers. */
  onPassComplete?: () => Promise<void>
  signal: AbortSignal
  /** Attempts per issue for retryable provider failures. */
  maxAttempts?: number
  /** Rate-limit waits allowed per issue before it is counted as failed. */
  maxRateLimitWaits?: number
  /** Upper bound on rescans; each pass only handles issues not tried before. */
  maxPasses?: number
  /**
   * Pause between refreshes. `metadata:refresh` calls ComicVine directly and the
   * server's limiter is per instance, so the client paces itself to the same
   * 180 requests per hour budget.
   */
  gapMs?: number
  /** Consecutive issues failing only on thrown requests before the run stops. */
  maxConsecutiveThrownIssues?: number
}

const DEFAULT_RATE_LIMIT_WAIT_SECONDS = 60
const RETRY_BACKOFF_MS = 2000

const RETRYABLE: ReadonlySet<MetadataRefreshResponse['outcome']> = new Set([
  'timeout',
  'provider_unavailable',
  'invalid_response',
  'persist_failed',
])

type IssueResult = 'refreshed' | 'skipped' | 'failed' | 'failed_thrown' | 'stop' | 'cancelled'

const DISCONNECTED_MESSAGE =
  'Lost contact with the server after several failures in a row. Covers refreshed so far are saved; press Repair again to continue.'

/**
 * Browser-driven bulk cover repair (#6381).
 *
 * Series-mapping commits persist identities without hydration (#5922), and a
 * long-running server job does not fit the deployment, so the open tab drives
 * one short exact-issue `metadata:refresh` at a time. The server's
 * missing-cover projection is the only progress record: every pass rescans it,
 * which picks up issues past the per-series row cap and makes a rerun resume
 * where a closed tab stopped. An issue is attempted at most once per run, so
 * an issue ComicVine has no art for cannot loop forever.
 */
export async function runCoverRepair(deps: CoverRepairDeps): Promise<CoverRepairSummary> {
  const maxAttempts = deps.maxAttempts ?? 3
  const maxRateLimitWaits = deps.maxRateLimitWaits ?? 10
  const maxPasses = deps.maxPasses ?? 50
  const gapMs = deps.gapMs ?? 20_000
  const maxConsecutiveThrownIssues = deps.maxConsecutiveThrownIssues ?? 3
  const tried = new Set<number>()
  // Issues whose refresh succeeded: only these can honestly be called "no art".
  const refreshedIds = new Set<number>()
  let scanIncomplete = false
  const totals = { refreshed: 0, failed: 0, skipped: 0 }
  let stillMissing: number | null = null
  let unreached: number | null = null
  let consecutiveThrownIssues = 0

  const summary = (status: CoverRepairStatus, message: string | null = null): CoverRepairSummary => ({
    status,
    ...totals,
    stillMissing,
    unreached,
    scanIncomplete,
    message,
  })

  const emit = (
    pass: number,
    phase: CoverRepairPhase,
    remaining: number,
    current: string | null = null,
    waitSeconds: number | null = null,
  ) => deps.onProgress({ phase, pass, ...totals, remaining, current, waitSeconds })

  const refreshOne = async (
    pass: number,
    candidate: CoverRepairCandidate,
    remaining: number,
  ): Promise<IssueResult> => {
    let attempts = 0
    let rateLimitWaits = 0
    let onlyThrown = true
    for (;;) {
      if (deps.signal.aborted) return 'cancelled'
      emit(pass, 'refreshing', remaining, candidate.label)
      let result: MetadataRefreshResponse | null = null
      try {
        result = await deps.refresh(candidate.issueId)
      } catch (error) {
        console.warn('cover repair: refresh request failed', candidate.issueId, error)
        result = null
      }
      const outcome = result?.outcome ?? null
      if (outcome !== null) onlyThrown = false
      if (outcome === 'complete' || outcome === 'no_credits') return 'refreshed'
      if (outcome === 'not_confirmed') return 'skipped'
      if (outcome === 'provider_not_configured') return 'stop'
      if (outcome === 'rate_limited') {
        rateLimitWaits += 1
        if (rateLimitWaits > maxRateLimitWaits) return 'failed'
        const seconds = result?.retry_after_seconds ?? DEFAULT_RATE_LIMIT_WAIT_SECONDS
        emit(pass, 'waiting', remaining, candidate.label, seconds)
        await deps.sleep(seconds * 1000, deps.signal)
        continue
      }
      // A thrown request, a retryable provider outcome, or an unknown one.
      if (outcome !== null && !RETRYABLE.has(outcome)) return 'failed'
      attempts += 1
      if (attempts >= maxAttempts) return onlyThrown ? 'failed_thrown' : 'failed'
      await deps.sleep(RETRY_BACKOFF_MS * attempts, deps.signal)
    }
  }

  for (let pass = 1; pass <= maxPasses; pass += 1) {
    if (deps.signal.aborted) return summary('cancelled')
    emit(pass, 'scanning', 0)
    let scan: CoverRepairScan
    try {
      scan = await deps.scan()
    } catch (error) {
      console.warn('cover repair: missing-cover scan failed', error)
      return summary(
        'stopped',
        totals.refreshed > 0
          ? 'Could not load the series missing covers. Covers refreshed so far are saved; press Repair again to continue.'
          : 'Could not load the series missing covers. Nothing was changed; try again.',
      )
    }
    if (!scan.complete) scanIncomplete = true
    stillMissing = scan.candidates.filter((candidate) => refreshedIds.has(candidate.issueId)).length
    unreached = Math.max(0, scan.mappedMissingTotal - scan.candidates.length)
    const fresh = scan.candidates.filter((candidate) => !tried.has(candidate.issueId))
    if (fresh.length === 0) return summary('done')

    for (const [index, candidate] of fresh.entries()) {
      tried.add(candidate.issueId)
      const outcome = await refreshOne(pass, candidate, fresh.length - index)
      if (outcome === 'cancelled') {
        await deps.onPassComplete?.()
        return summary('cancelled')
      }
      if (outcome === 'stop') {
        await deps.onPassComplete?.()
        return summary('stopped', 'ComicVine is not configured on this server, so covers cannot be refreshed.')
      }
      if (outcome === 'failed_thrown') {
        totals.failed += 1
        consecutiveThrownIssues += 1
        if (consecutiveThrownIssues >= maxConsecutiveThrownIssues) {
          await deps.onPassComplete?.()
          return summary('stopped', DISCONNECTED_MESSAGE)
        }
      } else {
        consecutiveThrownIssues = 0
        totals[outcome] += 1
        if (outcome === 'refreshed') refreshedIds.add(candidate.issueId)
      }
      if (gapMs > 0 && index < fresh.length - 1) await deps.sleep(gapMs, deps.signal)
    }
    await deps.onPassComplete?.()
  }
  return summary('done')
}

/** `setTimeout` sleep that resolves early (never rejects) when the run is cancelled. */
export function abortableSleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve()
      return
    }
    const done = () => {
      clearTimeout(timer)
      signal.removeEventListener('abort', done)
      resolve()
    }
    const timer = setTimeout(done, ms)
    signal.addEventListener('abort', done)
  })
}
