import { describe, expect, it, vi } from 'vitest'
import type { MetadataRefreshResponse } from '../services/api-comicvine'
import {
  MISSING_COVER_SCAN_PAGE_SIZE,
  actionableMissingCoverIssues,
  fetchMissingCoverIssues,
  runBulkCoverRepair,
  type BulkCoverRepairProgress,
} from '../pages/QueuePage/bulkCoverRepair'
import type { ThreadListItem, ThreadMaintenanceIssue } from '../types'

function issue(
  issueId: number,
  overrides: Partial<ThreadMaintenanceIssue> = {},
): ThreadMaintenanceIssue {
  return {
    issue_id: issueId,
    issue_number: String(issueId),
    status: 'unread',
    has_confirmed_identity: true,
    cover_image_url: null,
    ...overrides,
  }
}

function refreshResult(
  outcome: MetadataRefreshResponse['outcome'],
  retryAfterSeconds: number | null = null,
): MetadataRefreshResponse {
  return {
    issue_id: 1,
    refreshed: true,
    outcome,
    retry_after_seconds: retryAfterSeconds,
  }
}

function threadWith(affected: ThreadMaintenanceIssue[]): ThreadListItem {
  return {
    // SAFETY: the running tests only read `maintenance` from this list item.
    id: 1,
    title: 'Stormwatch',
    status: 'active',
    queue_position: 1,
    issues_remaining: affected.length,
    maintenance: {
      unmapped_issue_count: 0,
      mapped_missing_cover_count: affected.length,
      missing_cover_issue_count: affected.length,
      affected_issue_count: affected.length,
      affected_issues: affected,
      affected_issue_limit_reached: false,
    },
  } as ThreadListItem
}

function run(
  overrides: Partial<Parameters<typeof runBulkCoverRepair>[0]> = {},
): Promise<BulkCoverRepairProgress> {
  return runBulkCoverRepair({
    fetchPass: vi.fn().mockResolvedValue([]),
    refreshIssue: vi.fn().mockResolvedValue(refreshResult('complete')),
    invalidate: vi.fn().mockResolvedValue(undefined),
    signal: new AbortController().signal,
    onProgress: vi.fn(),
    ...overrides,
  })
}

describe('actionableMissingCoverIssues', () => {
  it('keeps only deduplicated confirmed issues without a stored cover', () => {
    const actionable = actionableMissingCoverIssues([
      issue(1),
      issue(1),
      issue(2, { has_confirmed_identity: false }),
      issue(3, { cover_image_url: 'https://comicvine.example/3.jpg' }),
      issue(4),
      issue(5, { cover_image_url: '' }),
    ])

    expect(actionable.map((row) => row.issue_id)).toEqual([1, 4, 5])
  })
})

describe('fetchMissingCoverIssues', () => {
  it('pages the missing-cover filter and ignores covered reads from the next page', async () => {
    const list = vi
      .fn()
      .mockResolvedValueOnce({
        threads: [
          threadWith([
            issue(1),
            issue(2, { has_confirmed_identity: false }),
            issue(3, { cover_image_url: 'https://comicvine.example/3.jpg' }),
          ]),
        ],
        next_page_token: 'page-2',
      })
      .mockResolvedValueOnce({
        threads: [threadWith([issue(4), issue(1)])],
        next_page_token: null,
      })

    const result = await fetchMissingCoverIssues(list)

    expect(list).toHaveBeenNthCalledWith(
      1,
      { browse: 'missing_cover', sort: 'position', page_size: MISSING_COVER_SCAN_PAGE_SIZE },
      null,
    )
    expect(list).toHaveBeenNthCalledWith(
      2,
      { browse: 'missing_cover', sort: 'position', page_size: MISSING_COVER_SCAN_PAGE_SIZE },
      'page-2',
    )
    expect(actionableMissingCoverIssues(result).map((row) => row.issue_id)).toEqual([1, 4])
  })
})

describe('runBulkCoverRepair', () => {
  it('refreshes actionable issues sequentially, then re-reads the filter', async () => {
    const calls: number[] = []
    let inFlight = false
    const fetchPass = vi
      .fn()
      .mockResolvedValueOnce([issue(1), issue(2), issue(3, { has_confirmed_identity: false })])
      .mockResolvedValueOnce([])
    const refreshIssue = vi.fn(async (issueId: number) => {
      expect(inFlight).toBe(false)
      inFlight = true
      calls.push(issueId)
      await Promise.resolve()
      inFlight = false
      return refreshResult('complete')
    })
    const invalidate = vi.fn().mockResolvedValue(undefined)

    const final = await run({ fetchPass, refreshIssue, invalidate })

    expect(calls).toEqual([1, 2])
    expect(final.status).toBe('complete')
    expect(final.repaired).toBe(2)
    expect(final.pass).toBe(1)
    expect(invalidate).toHaveBeenCalledTimes(1)
    expect(fetchPass).toHaveBeenCalledTimes(2)
  })

  it('waits for the provider rate limit before retrying the same issue', async () => {
    const sleep = vi.fn().mockResolvedValue(undefined)
    const refreshIssue = vi
      .fn()
      .mockResolvedValueOnce(refreshResult('rate_limited', 7))
      .mockResolvedValueOnce(refreshResult('complete'))
    const fetchPass = vi.fn().mockResolvedValueOnce([issue(1)]).mockResolvedValueOnce([])

    const final = await run({ fetchPass, refreshIssue, sleep })

    expect(sleep).toHaveBeenCalledWith(7000, expect.anything())
    expect(refreshIssue).toHaveBeenCalledTimes(2)
    expect(final.status).toBe('complete')
    expect(final.repaired).toBe(1)
    expect(final.attempts).toBe(2)
  })

  it('stops the whole run when ComicVine is not configured', async () => {
    const refreshIssue = vi.fn().mockResolvedValue(refreshResult('provider_not_configured'))
    const fetchPass = vi.fn().mockResolvedValue([issue(1), issue(2)])

    const final = await run({ fetchPass, refreshIssue })

    expect(final.status).toBe('stopped')
    expect(final.message).toMatch(/not configured/i)
    expect(refreshIssue).toHaveBeenCalledTimes(1)
    expect(fetchPass).toHaveBeenCalledTimes(1)
  })

  it('skips a confirmed issue whose successful refresh still has no cover', async () => {
    const refreshIssue = vi.fn().mockResolvedValue(refreshResult('complete'))
    // Issue 1 never gains provider art; issue 2 does and leaves the filter.
    const fetchPass = vi
      .fn()
      .mockResolvedValueOnce([issue(1), issue(2)])
      .mockResolvedValueOnce([issue(1)])

    const final = await run({ fetchPass, refreshIssue })

    expect(refreshIssue).toHaveBeenCalledTimes(2)
    expect(refreshIssue).toHaveBeenNthCalledWith(1, 1)
    expect(refreshIssue).toHaveBeenNthCalledWith(2, 2)
    expect(fetchPass).toHaveBeenCalledTimes(2)
    expect(final.status).toBe('complete')
    expect(final.repaired).toBe(1)
    expect(final.withoutCover).toBe(1)
  })

  it('repeats passes so issues behind the per-series window are repaired', async () => {
    const refreshIssue = vi.fn().mockResolvedValue(refreshResult('complete'))
    const fetchPass = vi
      .fn()
      .mockResolvedValueOnce([issue(1)])
      .mockResolvedValueOnce([issue(2)])
      .mockResolvedValueOnce([])

    const final = await run({ fetchPass, refreshIssue })

    expect(refreshIssue.mock.calls.map(([id]) => id)).toEqual([1, 2])
    expect(final.status).toBe('complete')
    expect(final.pass).toBe(2)
    expect(final.repaired).toBe(2)
  })

  it('retries transient provider failures a few times before giving up', async () => {
    const refreshIssue = vi
      .fn()
      .mockResolvedValueOnce(refreshResult('timeout'))
      .mockResolvedValueOnce(refreshResult('provider_unavailable'))
      .mockResolvedValueOnce(refreshResult('complete'))
    const fetchPass = vi.fn().mockResolvedValueOnce([issue(1)]).mockResolvedValueOnce([])

    const final = await run({ fetchPass, refreshIssue })

    expect(refreshIssue).toHaveBeenCalledTimes(3)
    expect(final.status).toBe('complete')
    expect(final.repaired).toBe(1)
  })

  it('exhausts the retry budget and stops repeating the same issue', async () => {
    const refreshIssue = vi.fn().mockResolvedValue(refreshResult('invalid_response'))
    const fetchPass = vi.fn().mockResolvedValue([issue(1)])

    const final = await run({ fetchPass, refreshIssue, maxAttempts: 2 })

    expect(refreshIssue).toHaveBeenCalledTimes(2)
    expect(fetchPass).toHaveBeenCalledTimes(2)
    expect(final.status).toBe('complete')
    expect(final.failed).toBe(1)
    expect(final.remaining).toBe(0)
  })

  it('retries a transport failure instead of aborting the pass', async () => {
    const refreshIssue = vi
      .fn()
      .mockRejectedValueOnce(new Error('network down'))
      .mockResolvedValueOnce(refreshResult('complete'))
    const fetchPass = vi.fn().mockResolvedValueOnce([issue(1)]).mockResolvedValueOnce([])

    const final = await run({ fetchPass, refreshIssue })

    expect(refreshIssue).toHaveBeenCalledTimes(2)
    expect(final.status).toBe('complete')
    expect(final.repaired).toBe(1)
  })

  it('cancels between sequential refreshes without starting the next issue', async () => {
    const controller = new AbortController()
    const refreshIssue = vi.fn(async () => {
      controller.abort()
      return refreshResult('complete')
    })
    const fetchPass = vi.fn().mockResolvedValue([issue(1), issue(2)])

    const final = await run({ fetchPass, refreshIssue, signal: controller.signal })

    expect(final.status).toBe('cancelled')
    expect(refreshIssue).toHaveBeenCalledTimes(1)
  })

  it('reports a filter read failure without touching the provider', async () => {
    const refreshIssue = vi.fn()
    const fetchPass = vi.fn().mockRejectedValue(new Error('queue down'))

    const final = await run({ fetchPass, refreshIssue })

    expect(final.status).toBe('failed')
    expect(final.message).toMatch(/could not read/i)
    expect(refreshIssue).not.toHaveBeenCalled()
  })

  it('completes immediately when no confirmed issue is missing a cover', async () => {
    const refreshIssue = vi.fn()
    const fetchPass = vi.fn().mockResolvedValue([
      issue(1, { has_confirmed_identity: false }),
      issue(2, { cover_image_url: 'https://comicvine.example/2.jpg' }),
    ])

    const final = await run({ fetchPass, refreshIssue })

    expect(final.status).toBe('complete')
    expect(final.message).toMatch(/No confirmed comics were missing a cover/)
    expect(refreshIssue).not.toHaveBeenCalled()
  })
})
