import { useCallback, useEffect, useRef, useState } from 'react'
import type { MetadataRefreshResponse } from '../../services/api-comicvine'
import { comicVineApi } from '../../services/api-comicvine'
import { queryClient } from '../../query/queryClient'
import { invalidateAfterCoverRefresh } from '../../query/coverRefreshEffects'
import type { ThreadMaintenanceIssue } from '../../types'
import {
  fetchMissingCoverIssues,
  runBulkCoverRepair,
  type BulkCoverRepairProgress,
} from './bulkCoverRepair'

export interface UseBulkCoverRepairOptions {
  /** Injectable filter reader; defaults to paging the live Queue API. */
  fetchPass?: () => Promise<ThreadMaintenanceIssue[]>
  /** Injectable exact-issue refresh; defaults to the canonical ComicVine API. */
  refreshIssue?: (issueId: number) => Promise<MetadataRefreshResponse>
  /** Injectable cache reconciliation for tests and alternate hosts. */
  invalidate?: () => Promise<void>
  /** Retries per issue for transient provider failures. */
  maxAttempts?: number
  /** Injected provider wait, so tests can resolve rate limits deterministically. */
  sleep?: (milliseconds: number, signal: AbortSignal) => Promise<void>
}

export interface UseBulkCoverRepairState extends BulkCoverRepairProgress {
  isRunning: boolean
  start: () => void
  cancel: () => void
}

const IDLE: BulkCoverRepairProgress = {
  status: 'idle',
  pass: 0,
  attempts: 0,
  repaired: 0,
  withoutCover: 0,
  failed: 0,
  remaining: 0,
  waitingForSeconds: null,
  message: null,
}

/**
 * Browser-owned bulk cover repair for the Queue's missing-cover filter (#6381).
 *
 * Queue series mapping intentionally saves confirmed identities without
 * hydration (`#5922`), so covers only filled in when a reader opened each issue
 * or pressed Refresh cover. This hook drives the same bounded synchronous
 * `metadata:refresh` endpoint one issue at a time, so the Vercel deployment
 * needs no background worker or long-running job.
 *
 * The Queue filter stays the source of truth: every pass re-reads it after
 * repairs, which both reveals issues behind the 50-per-series window and lets a
 * closed tab resume naturally on the next press. There is no client-side
 * progress file and no retry after unmount.
 */
export function useBulkCoverRepair(
  options: UseBulkCoverRepairOptions = {},
): UseBulkCoverRepairState {
  const [progress, setProgress] = useState<BulkCoverRepairProgress>(IDLE)
  const controllerRef = useRef<AbortController | null>(null)
  const mountedRef = useRef(true)
  const optionsRef = useRef(options)
  optionsRef.current = options

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      controllerRef.current?.abort()
      controllerRef.current = null
    }
  }, [])

  const start = useCallback(() => {
    if (controllerRef.current !== null) return

    const controller = new AbortController()
    controllerRef.current = controller
    setProgress({ ...IDLE, status: 'running' })

    void runBulkCoverRepair({
      fetchPass: optionsRef.current.fetchPass ?? (() => fetchMissingCoverIssues()),
      refreshIssue:
        optionsRef.current.refreshIssue ?? ((issueId) => comicVineApi.refreshMetadata(issueId)),
      invalidate:
        optionsRef.current.invalidate ?? (() => invalidateAfterCoverRefresh(queryClient)),
      signal: controller.signal,
      maxAttempts: optionsRef.current.maxAttempts,
      sleep: optionsRef.current.sleep,
      onProgress: (next) => {
        if (mountedRef.current) setProgress(next)
      },
    })
      .then((final) => {
        if (mountedRef.current) setProgress(final)
      })
      .catch(() => {
        if (!mountedRef.current) return
        setProgress((current) => ({
          ...current,
          status: 'failed',
          message: 'Cover repair stopped unexpectedly. Try again.',
        }))
      })
      .finally(() => {
        if (controllerRef.current === controller) controllerRef.current = null
      })
  }, [])

  const cancel = useCallback(() => {
    controllerRef.current?.abort()
  }, [])

  return {
    ...progress,
    isRunning: progress.status === 'running',
    start,
    cancel,
  }
}
