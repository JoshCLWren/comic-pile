/**
 * Recovery invalidation for the shared issue mapping control (#6159).
 *
 * A committed confirm/replace/remove must reconcile Roll, Queue, Reading List
 * readers and History; a cancelled or failed attempt must not invalidate
 * anything it never committed. These cases live beside the main interaction
 * suite so each file stays inside the source-size limit.
 */
import { act, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { MockInstance } from 'vitest'
import ComicIssueMappingAction from '../components/ComicIssueMappingAction'
import { useComicIssueMapping } from '../hooks/useComicIssueMapping'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import type { IssueIdentityResponse } from '../services/api-comicvine'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const IDENTITY = 'GET /api/v2/comicvine/issues/77/identity'
const REMOVE = 'DELETE /api/v2/comicvine/issues/77/identity'
const WRITES = new Set([
  'POST /api/v2/comicvine/issues/77/identity:confirm',
  'POST /api/v2/comicvine/issues/77/identity:replace',
  REMOVE,
])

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

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let removeReplies: LedgerResponse[]
let invalidateSpy: MockInstance<typeof queryClient.invalidateQueries>

/** Mapping writes (confirm, replace, remove) that reached the server. */
function writesSent(): string[] {
  return ledger
    .requests()
    .map((request) => `${request.method} ${request.path}`)
    .filter((key) => WRITES.has(key))
}

beforeEach(() => {
  removeReplies = []
  invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')
  ledger = installNetworkLedger(api, {
    handlers: {
      [IDENTITY]: () => ({ data: UNMAPPED }),
      [REMOVE]: () => removeReplies.shift() ?? { data: UNMAPPED },
      'GET /api/v2/comicvine/search/series': () => ({
        data: {
          query: 'Hellboy in Hell',
          results: [],
          total_available: 0,
          offset: 0,
          limit: 10,
          has_more: false,
          next_offset: null,
        },
      }),
      'GET /api/v2/issues/77/comicvine': () => ({ data: null }),
      'GET /api/v2/comicvine/issues/77/metadata:corrections': () => ({
        data: { issue_id: 77, corrections: [] },
      }),
    },
  })
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
  invalidateSpy.mockRestore()
  queryClient.clear()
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

  expect(writesSent()).toEqual([])
  expect(invalidateSpy).not.toHaveBeenCalled()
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

  expect(writesSent()).toEqual([])
  expect(invalidateSpy).not.toHaveBeenCalled()
})

it('does not invalidate reader surfaces when a removal fails, then does once on retry', async () => {
  removeReplies.push({ status: 503, data: { detail: 'offline' } })
  const { result } = renderHook(() =>
    useComicIssueMapping({
      issueId: 77,
      threadTitle: 'Hellboy in Hell',
      issueNumber: '1',
      initialIdentity: MAPPED,
    }),
  )

  await act(async () => { await result.current.handleRemoveMapping() })
  expect(writesSent()).toEqual([REMOVE])
  expect(invalidateSpy).not.toHaveBeenCalled()

  await act(async () => { await result.current.handleRemoveMapping() })
  expect(writesSent()).toEqual([REMOVE, REMOVE])
  expect(invalidateSpy).toHaveBeenCalledWith(
    expect.objectContaining({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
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

  await waitFor(() => expect(writesSent()).toEqual([REMOVE]))
  for (const key of [
    queryKeys.queue.all,
    queryKeys.customCBLs.all,
    queryKeys.readingPlans.all,
    queryKeys.activity.all,
    queryKeys.issueCards.all,
  ]) {
    await waitFor(() =>
      expect(invalidateSpy).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      ),
    )
  }
})
