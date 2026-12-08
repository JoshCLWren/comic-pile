/**
 * Recovery invalidation for the shared issue mapping control (#6159).
 *
 * A committed confirm/replace/remove must reconcile Roll, Queue, Reading List
 * readers and History; a cancelled or failed attempt must not invalidate
 * anything it never committed. These cases live beside the main interaction
 * suite so each file stays inside the source-size limit.
 */
import { act, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react'
import { beforeEach, expect, it, vi } from 'vitest'
import type { IssueIdentityResponse } from '../services/api-comicvine'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { useComicIssueMapping } from '../hooks/useComicIssueMapping'

const {
  searchSeriesSpy,
  getIssueIdentitySpy,
  confirmIdentitySpy,
  replaceIdentitySpy,
  removeIdentitySpy,
} = vi.hoisted(() => ({
  searchSeriesSpy: vi.fn(),
  getIssueIdentitySpy: vi.fn(),
  confirmIdentitySpy: vi.fn(),
  replaceIdentitySpy: vi.fn(),
  removeIdentitySpy: vi.fn(),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: searchSeriesSpy,
    getSeriesIssues: vi.fn().mockResolvedValue({ comicvine_volume_id: 42, series_name: '', issues: [] }),
    getIssueIntelligence: vi.fn().mockResolvedValue(null),
    getIssueIdentity: getIssueIdentitySpy,
    confirmIdentity: confirmIdentitySpy,
    replaceIdentity: replaceIdentitySpy,
    removeIdentity: removeIdentitySpy,
    refreshMetadata: vi.fn(),
    applyCorrection: vi.fn(),
    listCorrections: vi.fn().mockResolvedValue([]),
    revertCorrection: vi.fn(),
  },
}))

vi.mock('../query/queryClient', () => ({
  queryClient: {
    cancelQueries: vi.fn().mockResolvedValue(undefined),
    invalidateQueries: vi.fn().mockResolvedValue(undefined),
    setQueryData: vi.fn(),
    getQueriesData: vi.fn(() => []),
  },
}))

import ComicIssueMappingAction from '../components/ComicIssueMappingAction'

const UNMAPPED: IssueIdentityResponse = {
  issue_id: 77,
  thread_id: 7,
  thread_title: 'Hellboy in Hell',
  has_confirmed_identity: false,
  comicvine_issue_id: null,
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}

const MAPPED: IssueIdentityResponse = {
  ...UNMAPPED,
  has_confirmed_identity: true,
  comicvine_issue_id: '36956',
  confirmed_mappings: [],
}

beforeEach(() => {
  vi.clearAllMocks()
  getIssueIdentitySpy.mockResolvedValue(UNMAPPED)
  removeIdentitySpy.mockResolvedValue(UNMAPPED)
  searchSeriesSpy.mockResolvedValue({
    query: 'Hellboy in Hell',
    results: [],
    total_available: 0,
    offset: 0,
    limit: 10,
    has_more: false,
    next_offset: null,
  })
})

it('does not invalidate mapping caches when the mapping dialog is cancelled', async () => {
  render(
    <ComicIssueMappingAction
      issueId={77}
      threadTitle="Hellboy in Hell"
      issueNumber="1"
      initialIdentity={MAPPED}
    />,
  )

  fireEvent.click(screen.getByTestId('comic-mapping-change'))
  fireEvent.click(await screen.findByLabelText('Close modal'))

  expect(confirmIdentitySpy).not.toHaveBeenCalled()
  expect(replaceIdentitySpy).not.toHaveBeenCalled()
  expect(queryClient.invalidateQueries).not.toHaveBeenCalled()
})

it('does not invalidate when the removal confirmation is cancelled', async () => {
  render(
    <ComicIssueMappingAction
      issueId={77}
      threadTitle="Hellboy in Hell"
      issueNumber="1"
      initialIdentity={MAPPED}
    />,
  )

  fireEvent.click(screen.getByTestId('comic-mapping-remove'))
  fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }))

  expect(removeIdentitySpy).not.toHaveBeenCalled()
  expect(queryClient.invalidateQueries).not.toHaveBeenCalled()
})

it('does not invalidate reader surfaces when a removal fails, then does once on retry', async () => {
  removeIdentitySpy.mockRejectedValueOnce(new Error('offline'))
  const { result } = renderHook(() =>
    useComicIssueMapping({
      issueId: 77,
      threadTitle: 'Hellboy in Hell',
      issueNumber: '1',
      initialIdentity: MAPPED,
    }),
  )

  await act(async () => { await result.current.handleRemoveMapping() })
  expect(queryClient.invalidateQueries).not.toHaveBeenCalled()

  await act(async () => { await result.current.handleRemoveMapping() })
  expect(queryClient.invalidateQueries).toHaveBeenCalledWith(
    expect.objectContaining({ queryKey: queryKeys.roll.bootstrap() }),
  )
})

it('reconciles Roll, Queue, list reader and History after a committed removal', async () => {
  render(
    <ComicIssueMappingAction
      issueId={77}
      threadTitle="Hellboy in Hell"
      issueNumber="1"
      initialIdentity={MAPPED}
    />,
  )

  fireEvent.click(screen.getByTestId('comic-mapping-remove'))
  fireEvent.click(await screen.findByText('Remove mapping'))

  await waitFor(() => expect(removeIdentitySpy).toHaveBeenCalledWith(77))
  for (const key of [
    queryKeys.roll.bootstrap(),
    queryKeys.queue.all,
    queryKeys.customCBLs.all,
    queryKeys.readingPlans.all,
    queryKeys.activity.all,
    queryKeys.issueCards.all,
  ]) {
    await waitFor(() =>
      expect(queryClient.invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      ),
    )
  }
})
