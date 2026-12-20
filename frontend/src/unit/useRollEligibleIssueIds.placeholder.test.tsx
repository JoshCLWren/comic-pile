import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import type { ReactNode } from 'react'
import { describe, expect, it } from 'vitest'
import { useRollEligibleIssueIds } from '../hooks/useRollResources'
import { queryKeys } from '../query/queryKeys'
import { writeRollSnoozes } from '../services/api-roll'
import { rollResourcesApi, type EligibleIssueIdsResponse, type RollResourcesApi } from '../services/rollResourcesApi'

function eligible(threadIds: number[]): EligibleIssueIdsResponse {
  const issueIds = threadIds.map((id) => id * 10)
  const faces: EligibleIssueIdsResponse['face_plan']['faces'] = threadIds.map((threadId, index) => ({
    number: index + 1,
    kind: 'comic' as const,
    thread_id: threadId,
    issue_id: issueIds[index],
  }))
  if (threadIds.length >= 2) {
    for (let number = threadIds.length + 1; number <= 6; number += 1) faces.push({ number, kind: 'roll_again' })
  }
  return {
    die: 6,
    graph_status: 'ok',
    pool_reason: 'ready',
    thread_ids: threadIds,
    issue_ids: issueIds,
    face_plan: {
      die: 6,
      comic_count: threadIds.length,
      requires_roll: threadIds.length >= 2,
      resolving_faces: threadIds.map((_, index) => index + 1),
      faces,
    },
  }
}

describe('useRollEligibleIssueIds (#6778)', () => {
  it('keeps the previous pool while an unsnooze refetches, so Roll does not reload', async () => {
    const pending: Array<(value: EligibleIssueIdsResponse) => void> = []
    const calls: number[][] = []
    // A faithful transport: only the eligible read is replaced, by a deferred one.
    const api: RollResourcesApi = {
      ...rollResourcesApi,
      eligibleIssueIds: (snoozed: readonly number[] = []) => {
        calls.push([...snoozed])
        return new Promise<EligibleIssueIdsResponse>((resolve) => pending.push(resolve))
      },
    }
    writeRollSnoozes([2])
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )

    const { result } = renderHook(() => useRollEligibleIssueIds(api), { wrapper })
    await waitFor(() => expect(pending).toHaveLength(1))
    pending[0](eligible([1, 3]))
    await waitFor(() => expect(result.current.data?.thread_ids).toEqual([1, 3]))

    // Unsnoozing series 2 clears it from the browser list and invalidates the
    // one canonical pool key: the previous read stays on screen while the
    // refetch runs instead of dropping Roll to its full-page loader.
    writeRollSnoozes([])
    await act(async () => {
      void client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
    })
    await waitFor(() => expect(pending).toHaveLength(2))
    expect(calls).toEqual([[2], []])
    expect(result.current.isPending).toBe(false)
    expect(result.current.data?.thread_ids).toEqual([1, 3])

    pending[1](eligible([1, 2, 3]))
    await waitFor(() => expect(result.current.data?.thread_ids).toEqual([1, 2, 3]))
  })
})
