import { useCallback, useEffect, useRef, useState } from 'react'
import { collectAllPages } from '../../pagination/collectAllPages'
import { queryClient } from '../../query/queryClient'
import { invalidateAfterCoverRefresh } from '../../query/coverRefreshEffects'
import { comicVineApi } from '../../services/api-comicvine'
import { threadsApi } from '../../services/api-threads'
import type { ThreadListItem, ThreadListResponse } from '../../types'
import {
  abortableSleep,
  runCoverRepair,
  type CoverRepairCandidate,
  type CoverRepairProgress,
  type CoverRepairScan,
  type CoverRepairSummary,
} from './coverRepairRun'

const SCAN_PAGE_SIZE = 200

/** Confirmed-but-coverless rows from one page of the `missing_cover` projection. */
export function coverRepairCandidates(threads: ThreadListItem[], complete = true): CoverRepairScan {
  const candidates: CoverRepairCandidate[] = []
  let mappedMissingTotal = 0
  for (const thread of threads) {
    const maintenance = thread.maintenance
    if (!maintenance) continue
    mappedMissingTotal += maintenance.mapped_missing_cover_count
    for (const issue of maintenance.affected_issues) {
      if (!issue.has_confirmed_identity || issue.cover_image_url) continue
      candidates.push({ issueId: issue.issue_id, label: `${thread.title} #${issue.issue_number}` })
    }
  }
  return { candidates, mappedMissingTotal, complete }
}

/** Reads every active series in the server's `missing_cover` filter. */
export async function scanMissingCovers(
  list: (pageToken: string | null) => Promise<ThreadListResponse> = (pageToken) =>
    threadsApi.list({ browse: 'missing_cover', page_size: SCAN_PAGE_SIZE }, pageToken),
): Promise<CoverRepairScan> {
  const collected = await collectAllPages({
    fetchPage: list,
    selectItems: (page) => page.threads,
    selectNextToken: (page) => page.next_page_token || null,
  })
  return coverRepairCandidates(collected.items, collected.stopReason === 'exhausted')
}

export interface QueueCoverRepair {
  isRunning: boolean
  progress: CoverRepairProgress | null
  summary: CoverRepairSummary | null
  error: string | null
  start: () => void
  cancel: () => void
}

export interface QueueCoverRepairOptions {
  /** Override the pacing between refreshes (tests); defaults to the runner's budget. */
  gapMs?: number
  /** Override attempts per issue for retryable failures (tests). */
  maxAttempts?: number
}

/** Owns one browser-driven bulk cover repair run for the Queue (#6381). */
export function useQueueCoverRepair(options: QueueCoverRepairOptions = {}): QueueCoverRepair {
  const { gapMs, maxAttempts } = options
  const [isRunning, setIsRunning] = useState(false)
  const [progress, setProgress] = useState<CoverRepairProgress | null>(null)
  const [summary, setSummary] = useState<CoverRepairSummary | null>(null)
  const [error, setError] = useState<string | null>(null)
  const controller = useRef<AbortController | null>(null)

  // Leaving the Queue ends the run; pressing the button again resumes from the server's list.
  useEffect(() => () => controller.current?.abort(), [])

  const start = useCallback(() => {
    if (controller.current) return
    const run = new AbortController()
    controller.current = run
    setIsRunning(true)
    setSummary(null)
    setError(null)
    setProgress(null)
    void runCoverRepair({
      scan: () => scanMissingCovers(),
      refresh: (issueId) => comicVineApi.refreshMetadata(issueId),
      sleep: abortableSleep,
      onProgress: setProgress,
      onPassComplete: () => invalidateAfterCoverRefresh(queryClient),
      signal: run.signal,
      gapMs,
      maxAttempts,
    })
      .then(setSummary)
      .catch(() => {
        setError('Cover repair stopped unexpectedly. Any covers already refreshed are saved; press Repair again to continue.')
      })
      .finally(() => {
        controller.current = null
        setIsRunning(false)
        setProgress(null)
      })
  }, [gapMs, maxAttempts])

  const cancel = useCallback(() => controller.current?.abort(), [])

  return { isRunning, progress, summary, error, start, cancel }
}
