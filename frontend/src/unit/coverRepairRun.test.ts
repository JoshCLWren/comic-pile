import { describe, expect, it, vi } from 'vitest'
import {
  abortableSleep,
  runCoverRepair,
  type CoverRepairDeps,
  type CoverRepairScan,
} from '../pages/QueuePage/coverRepairRun'
import type { MetadataRefreshResponse } from '../services/api-comicvine'

type Outcome = MetadataRefreshResponse['outcome']

function response(issueId: number, outcome: Outcome, retryAfter: number | null = null): MetadataRefreshResponse {
  return {
    issue_id: issueId,
    refreshed: outcome === 'complete' || outcome === 'no_credits',
    comicvine_issue_id: String(issueId * 10),
    outcome,
    retry_after_seconds: retryAfter,
  }
}

function scanOf(ids: number[], mappedMissingTotal = ids.length): CoverRepairScan {
  return {
    candidates: ids.map((issueId) => ({ issueId, label: `Series #${issueId}` })),
    mappedMissingTotal,
    complete: true,
  }
}

interface Harness {
  deps: CoverRepairDeps
  refresh: ReturnType<typeof vi.fn<(issueId: number) => Promise<MetadataRefreshResponse>>>
  sleep: ReturnType<typeof vi.fn<(ms: number, signal: AbortSignal) => Promise<void>>>
  passes: ReturnType<typeof vi.fn<() => Promise<void>>>
  controller: AbortController
}

function harness(
  scans: CoverRepairScan[],
  refreshImpl: (issueId: number) => Promise<MetadataRefreshResponse>,
): Harness {
  const controller = new AbortController()
  const scanQueue = [...scans]
  const refresh = vi.fn(refreshImpl)
  const sleep = vi.fn<(ms: number, signal: AbortSignal) => Promise<void>>(() => Promise.resolve())
  const passes = vi.fn<() => Promise<void>>(() => Promise.resolve())
  const deps: CoverRepairDeps = {
    scan: () => Promise.resolve(scanQueue.shift() ?? scanOf([])),
    refresh,
    sleep,
    onProgress: () => {},
    onPassComplete: passes,
    signal: controller.signal,
    gapMs: 0,
  }
  return { deps, refresh, sleep, passes, controller }
}

describe('runCoverRepair', () => {
  it('refreshes each candidate one at a time and stops when a rescan has nothing new', async () => {
    let inFlight = 0
    let maxInFlight = 0
    const h = harness([scanOf([1, 2, 3]), scanOf([])], async (id) => {
      inFlight += 1
      maxInFlight = Math.max(maxInFlight, inFlight)
      await Promise.resolve()
      inFlight -= 1
      return response(id, 'complete')
    })

    const summary = await runCoverRepair(h.deps)

    expect(h.refresh.mock.calls.map(([id]) => id)).toEqual([1, 2, 3])
    expect(maxInFlight).toBe(1)
    expect(summary).toEqual({
      status: 'done', refreshed: 3, failed: 0, skipped: 0, stillMissing: 0, unreached: 0, scanIncomplete: false, message: null,
    })
    expect(h.passes).toHaveBeenCalledTimes(1)
  })

  it('rescans to reach issues past the per-series cap and never retries an issue without art', async () => {
    // Pass 2 lists issue 1 again (ComicVine has no art) plus newly visible issue 4.
    const h = harness([scanOf([1, 2]), scanOf([1, 4], 2), scanOf([1], 1)], async (id) =>
      response(id, 'complete'),
    )

    const summary = await runCoverRepair(h.deps)

    expect(h.refresh.mock.calls.map(([id]) => id)).toEqual([1, 2, 4])
    expect(summary.status).toBe('done')
    expect(summary.refreshed).toBe(3)
    expect(summary.stillMissing).toBe(1)
    expect(summary.unreached).toBe(0)
  })

  it('reports confirmed issues past the per-series cap as unreached instead of no-art', async () => {
    // The server counts 5 mapped issues without art but lists only issue 1 (cap reached).
    const h = harness([scanOf([1], 5), scanOf([1], 5)], async (id) => response(id, 'complete'))

    const summary = await runCoverRepair(h.deps)

    expect(summary).toMatchObject({ status: 'done', refreshed: 1, stillMissing: 1, unreached: 4 })
  })

  it('stops after consecutive issues fail only on thrown requests (lost connection)', async () => {
    const h = harness([scanOf([1, 2, 3, 4, 5])], async () => {
      throw new Error('offline')
    })

    const summary = await runCoverRepair({ ...h.deps, maxAttempts: 2, maxConsecutiveThrownIssues: 3 })

    expect(h.refresh.mock.calls.map(([id]) => id)).toEqual([1, 1, 2, 2, 3, 3])
    expect(summary.status).toBe('stopped')
    expect(summary.failed).toBe(3)
    expect(summary.message).toMatch(/press Repair again/)
  })

  it('keeps going when a single issue keeps erroring but the next one answers', async () => {
    const h = harness([scanOf([1, 2, 3, 4])], async (id) => {
      if (id === 1 || id === 3) throw new Error('500 for this issue')
      return response(id, 'complete')
    })

    const summary = await runCoverRepair({ ...h.deps, maxAttempts: 1, maxConsecutiveThrownIssues: 2 })

    expect(summary).toMatchObject({ status: 'done', refreshed: 2, failed: 2 })
  })

  it('never reports an issue that failed to refresh as having no ComicVine art', async () => {
    const h = harness([scanOf([1, 2]), scanOf([1, 2])], async (id) =>
      response(id, id === 1 ? 'complete' : 'persist_failed'),
    )

    const summary = await runCoverRepair({ ...h.deps, maxAttempts: 1 })

    expect(summary).toMatchObject({ refreshed: 1, failed: 1, stillMissing: 1 })
  })

  it('returns accumulated counts when a later scan fails', async () => {
    const scans = [scanOf([1, 2])]
    const h = harness(scans, async (id) => response(id, 'complete'))
    let calls = 0
    const scan = () => {
      calls += 1
      return calls === 1 ? Promise.resolve(scanOf([1, 2])) : Promise.reject(new Error('offline'))
    }

    const summary = await runCoverRepair({ ...h.deps, scan })

    expect(summary).toMatchObject({ status: 'stopped', refreshed: 2 })
    expect(summary.message).toMatch(/refreshed so far are saved/)
  })

  it('says nothing changed when the first scan fails', async () => {
    const h = harness([], async (id) => response(id, 'complete'))

    const summary = await runCoverRepair({ ...h.deps, scan: () => Promise.reject(new Error('offline')) })

    expect(summary).toMatchObject({ status: 'stopped', refreshed: 0 })
    expect(summary.message).toMatch(/Nothing was changed/)
    expect(h.refresh).not.toHaveBeenCalled()
  })

  it('flags a scan that could not read every series page', async () => {
    const h = harness([{ ...scanOf([]), complete: false }], async (id) => response(id, 'complete'))

    const summary = await runCoverRepair(h.deps)

    expect(summary).toMatchObject({ status: 'done', scanIncomplete: true })
  })

  it('paces at the 180-per-hour budget by default', async () => {
    const h = harness([scanOf([1, 2])], async (id) => response(id, 'complete'))
    const { gapMs: _ignored, ...defaults } = h.deps

    await runCoverRepair(defaults)

    expect(h.sleep.mock.calls.map(([ms]) => ms)).toEqual([20_000])
  })

  it('waits the provider retry-after on a rate limit and retries the same issue', async () => {
    const answers: MetadataRefreshResponse[] = [response(7, 'rate_limited', 45), response(7, 'complete')]
    const h = harness([scanOf([7])], async () => answers.shift() ?? response(7, 'complete'))

    const summary = await runCoverRepair(h.deps)

    expect(h.sleep).toHaveBeenCalledWith(45_000, h.controller.signal)
    expect(h.refresh).toHaveBeenCalledTimes(2)
    expect(summary.refreshed).toBe(1)
    expect(summary.failed).toBe(0)
  })

  it('retries transient failures a bounded number of times, then counts the issue as failed', async () => {
    const h = harness([scanOf([5, 6])], async (id) => {
      if (id === 5) throw new Error('network')
      return response(id, 'timeout')
    })

    const summary = await runCoverRepair({ ...h.deps, maxAttempts: 2 })

    expect(h.refresh.mock.calls.map(([id]) => id)).toEqual([5, 5, 6, 6])
    expect(summary.failed).toBe(2)
    expect(summary.status).toBe('done')
  })

  it('stops the whole run when ComicVine is not configured', async () => {
    const h = harness([scanOf([1, 2])], async (id) => response(id, 'provider_not_configured'))

    const summary = await runCoverRepair(h.deps)

    expect(h.refresh).toHaveBeenCalledTimes(1)
    expect(summary.status).toBe('stopped')
    expect(summary.message).toMatch(/not configured/)
    expect(h.passes).toHaveBeenCalledTimes(1)
  })

  it('skips issues that lost their confirmed identity', async () => {
    const h = harness([scanOf([1, 2])], async (id) =>
      response(id, id === 1 ? 'not_confirmed' : 'no_credits'),
    )

    const summary = await runCoverRepair(h.deps)

    expect(summary).toMatchObject({ skipped: 1, refreshed: 1, failed: 0 })
  })

  it('cancels between issues without refreshing the rest', async () => {
    const h = harness([scanOf([1, 2, 3])], async (id) => {
      if (id === 1) h.controller.abort()
      return response(id, 'complete')
    })

    const summary = await runCoverRepair(h.deps)

    expect(h.refresh).toHaveBeenCalledTimes(1)
    expect(summary.status).toBe('cancelled')
    expect(summary.refreshed).toBe(1)
    expect(h.passes).toHaveBeenCalledTimes(1)
  })

  it('reports each refresh through onProgress with the remaining count', async () => {
    const onProgress = vi.fn()
    const h = harness([scanOf([1, 2])], async (id) => response(id, 'complete'))

    await runCoverRepair({ ...h.deps, onProgress })

    const refreshing = onProgress.mock.calls
      .map(([progress]) => progress)
      .filter((progress) => progress.phase === 'refreshing')
    expect(refreshing.map((p) => [p.current, p.remaining, p.refreshed])).toEqual([
      ['Series #1', 2, 0],
      ['Series #2', 1, 1],
    ])
  })

  it('paces consecutive refreshes with the configured gap', async () => {
    const h = harness([scanOf([1, 2, 3])], async (id) => response(id, 'complete'))

    await runCoverRepair({ ...h.deps, gapMs: 1000 })

    expect(h.sleep.mock.calls.map(([ms]) => ms)).toEqual([1000, 1000])
  })
})

describe('abortableSleep', () => {
  it('resolves early when the run is cancelled', async () => {
    vi.useFakeTimers()
    try {
      const controller = new AbortController()
      const done = vi.fn()
      void abortableSleep(60_000, controller.signal).then(done)
      await vi.advanceTimersByTimeAsync(10)
      expect(done).not.toHaveBeenCalled()
      controller.abort()
      await vi.advanceTimersByTimeAsync(0)
      expect(done).toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })
})
