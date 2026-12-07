import userEvent from '@testing-library/user-event'
import { render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import QueueCoverRepairPanel, { QueueCoverRepair } from '../pages/QueuePage/QueueCoverRepairPanel'
import { scanMissingCovers, useQueueCoverRepair } from '../pages/QueuePage/useQueueCoverRepair'
import { comicVineApi } from '../services/api-comicvine'
import { threadsApi } from '../services/api-threads'
import type { ThreadListItem, ThreadListResponse } from '../types'

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: { refreshMetadata: vi.fn() },
}))
vi.mock('../services/api-threads', () => ({
  threadsApi: { list: vi.fn() },
}))
vi.mock('../query/coverRefreshEffects', () => ({
  invalidateAfterCoverRefresh: vi.fn(() => Promise.resolve()),
}))

function thread(id: number, title: string, issues: Array<[number, boolean, string | null]>): ThreadListItem {
  // SAFETY: the scan reads only id, title and maintenance; the rest of the row is irrelevant here.
  return {
    id,
    title,
    maintenance: {
      unmapped_issue_count: issues.filter(([, mapped]) => !mapped).length,
      mapped_missing_cover_count: issues.filter(([, mapped, cover]) => mapped && !cover).length,
      missing_cover_issue_count: issues.filter(([, , cover]) => !cover).length,
      affected_issue_count: issues.length,
      affected_issues: issues.map(([issue_id, has_confirmed_identity, cover_image_url]) => ({
        issue_id,
        issue_number: String(issue_id),
        status: 'unread',
        has_confirmed_identity,
        cover_image_url,
      })),
      affected_issue_limit_reached: false,
    },
  } as ThreadListItem
}

function page(threads: ThreadListItem[], next: string | null = null): ThreadListResponse {
  // SAFETY: the scan reads only threads and next_page_token from a collection page.
  return { threads, next_page_token: next } as ThreadListResponse
}

function Harness() {
  return <QueueCoverRepairPanel repair={useQueueCoverRepair({ gapMs: 0, maxAttempts: 1 })} />
}

describe('scanMissingCovers', () => {
  it('walks every page and keeps only mapped issues without a cover', async () => {
    const first = page([thread(1, 'Stormwatch', [[10, true, null], [11, false, null]])], 'p2')
    const second = page([thread(2, 'Planetary', [[20, true, null], [21, true, 'https://cv/x.jpg']])])
    const list = vi.fn((token: string | null) => Promise.resolve(token === 'p2' ? second : first))

    const scan = await scanMissingCovers(list)

    expect(list).toHaveBeenCalledTimes(2)
    expect(scan.candidates).toEqual([
      { issueId: 10, label: 'Stormwatch #10' },
      { issueId: 20, label: 'Planetary #20' },
    ])
    expect(scan.mappedMissingTotal).toBe(2)
  })
})

describe('QueueCoverRepairPanel', () => {
  beforeEach(() => {
    vi.mocked(threadsApi.list).mockReset()
    vi.mocked(comicVineApi.refreshMetadata).mockReset()
  })

  it('repairs every listed cover and reports the result', async () => {
    vi.mocked(threadsApi.list)
      .mockResolvedValueOnce(page([thread(1, 'Stormwatch', [[10, true, null], [11, true, null]])]))
      .mockResolvedValueOnce(page([]))
    vi.mocked(comicVineApi.refreshMetadata).mockImplementation((issueId) =>
      Promise.resolve({
        issue_id: issueId, refreshed: true, comicvine_issue_id: '1', outcome: 'complete', retry_after_seconds: null,
      }),
    )

    render(<Harness />)
    await userEvent.click(screen.getByTestId('queue-cover-repair-start'))

    await waitFor(
      () => expect(screen.getByTestId('queue-cover-repair-summary')).toHaveTextContent('Refreshed 2 comics.'),
      { timeout: 5000 },
    )
    expect(vi.mocked(threadsApi.list).mock.calls[0][0]).toMatchObject({ browse: 'missing_cover' })
    expect(comicVineApi.refreshMetadata).toHaveBeenCalledTimes(2)
  })

  it('shows a truthful error when the scan cannot load', async () => {
    vi.mocked(threadsApi.list).mockRejectedValue(new Error('offline'))

    render(<Harness />)
    await userEvent.click(screen.getByTestId('queue-cover-repair-start'))

    expect(await screen.findByRole('alert')).toHaveTextContent('Nothing was changed')
    expect(comicVineApi.refreshMetadata).not.toHaveBeenCalled()
  })

  it('reports comics past the per-series cap as not reached', async () => {
    const capped = thread(1, 'Stormwatch', [[10, true, null]])
    if (capped.maintenance) capped.maintenance.mapped_missing_cover_count = 4
    vi.mocked(threadsApi.list).mockResolvedValue(page([capped]))
    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValue({
      issue_id: 10, refreshed: true, comicvine_issue_id: '1', outcome: 'complete', retry_after_seconds: null,
    })

    render(<Harness />)
    await userEvent.click(screen.getByTestId('queue-cover-repair-start'))

    const summary = await screen.findByTestId('queue-cover-repair-summary')
    expect(summary).toHaveTextContent('1 mapped comic still has no cover on ComicVine.')
    expect(summary).toHaveTextContent('3 more mapped comics in very long series were not reached')
  })

  it('shows the lost-connection stop as an alert with the refreshed count', async () => {
    vi.mocked(threadsApi.list).mockResolvedValue(
      page([thread(1, 'Stormwatch', [[10, true, null], [11, true, null], [12, true, null], [13, true, null]])]),
    )
    vi.mocked(comicVineApi.refreshMetadata).mockImplementation((issueId) =>
      issueId === 10
        ? Promise.resolve({
            issue_id: 10, refreshed: true, comicvine_issue_id: '1', outcome: 'complete', retry_after_seconds: null,
          })
        : Promise.reject(new Error('offline')),
    )

    render(<Harness />)
    await userEvent.click(screen.getByTestId('queue-cover-repair-start'))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Lost contact with the server')
    expect(alert).toHaveTextContent('Refreshed 1 comic.')
  })

  it('ignores a second start while a run is in progress', async () => {
    let release: () => void = () => {}
    vi.mocked(threadsApi.list).mockImplementation(
      () => new Promise((resolve) => { release = () => resolve(page([])) }),
    )

    render(<Harness />)
    const start = screen.getByTestId('queue-cover-repair-start')
    await userEvent.click(start)
    expect(screen.getByTestId('queue-cover-repair-cancel')).toBeInTheDocument()
    expect(threadsApi.list).toHaveBeenCalledTimes(1)
    release()
    await screen.findByTestId('queue-cover-repair-summary')
  })

  it('aborts the run when the Queue unmounts', async () => {
    vi.mocked(threadsApi.list).mockResolvedValue(page([thread(1, 'Stormwatch', [[10, true, null], [11, true, null]])]))
    let resolveFirst: () => void = () => {}
    vi.mocked(comicVineApi.refreshMetadata).mockImplementation(
      (issueId) =>
        new Promise((resolve) => {
          resolveFirst = () => resolve({
            issue_id: issueId, refreshed: true, comicvine_issue_id: '1', outcome: 'complete', retry_after_seconds: null,
          })
        }),
    )

    const { unmount } = render(<Harness />)
    await userEvent.click(screen.getByTestId('queue-cover-repair-start'))
    await waitFor(() => expect(comicVineApi.refreshMetadata).toHaveBeenCalledTimes(1))
    unmount()
    resolveFirst()
    await new Promise((resolve) => setTimeout(resolve, 20))

    expect(comicVineApi.refreshMetadata).toHaveBeenCalledTimes(1)
  })

  it('shows the panel only in the missing-cover filter', () => {
    const { rerender } = render(<QueueCoverRepair browseFilter="all" />)
    expect(screen.queryByTestId('queue-cover-repair')).not.toBeInTheDocument()
    rerender(<QueueCoverRepair browseFilter="missing_cover" />)
    expect(screen.getByTestId('queue-cover-repair')).toBeInTheDocument()
  })
})
