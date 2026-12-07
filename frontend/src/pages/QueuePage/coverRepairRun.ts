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
  /** Confirmed issues still without a cover after the last scan; null if never rescanned. */
  stillMissing: number | null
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
  /** Pause between refreshes so one run never bursts the provider. */
  gapMs?: number
}

const DEFAULT_RATE_LIMIT_WAIT_SECONDS = 60
const RETRY_BACKOFF_MS = 2000

const RETRYABLE: ReadonlySet<MetadataRefreshResponse['outcome']> = new Set([
  'timeout',
  'provider_unavailable',
  'invalid_response',
  'persist_failed',
])

type IssueResult = 'refreshed' | 'skipped' | 'failed' | 'stop' | 'cancelled'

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
  const gapMs = deps.gapMs ?? 1000
  const tried = new Set<number>()
  const totals = { refreshed: 0, failed: 0, skipped: 0 }
  let stillMissing: number | null = null

  const summary = (status: CoverRepairStatus, message: string | null = null): CoverRepairSummary => ({
    status,
    ...totals,
    stillMissing,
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
    for (;;) {
      if (deps.signal.aborted) return 'cancelled'
      emit(pass, 'refreshing', remaining, candidate.label)
      let result: MetadataRefreshResponse | null = null
      try {
        result = await deps.refresh(candidate.issueId)
      } catch {
        result = null
      }
      const outcome = result?.outcome ?? null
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
      if (attempts >= maxAttempts) return 'failed'
      await deps.sleep(RETRY_BACKOFF_MS * attempts, deps.signal)
    }
  }

  for (let pass = 1; pass <= maxPasses; pass += 1) {
    if (deps.signal.aborted) return summary('cancelled')
    emit(pass, 'scanning', 0)
    const scan = await deps.scan()
    stillMissing = scan.mappedMissingTotal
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
      totals[outcome] += 1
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
