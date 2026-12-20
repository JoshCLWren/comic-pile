import type { ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClientProvider, QueryObserver } from '@tanstack/react-query'
import { expect, it, vi } from 'vitest'
import { useReroll, useRoll } from '../hooks/useRoll'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { rollApi } from '../services/api-roll'
import type { RollResponse } from '../types'

const committed: RollResponse = {
  thread_id: 42, title: 'Starman', issues_remaining: 3, queue_position: 1,
  die_size: 6, result: 1, offset: 0, snoozed_count: 0, issue_id: 601,
  issue_number: '61', next_issue_id: null, next_issue_number: null,
  total_issues: 80, reading_progress: null, face_landings: [1],
  resolving_face: 1, direct_face: 1,
}

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

it.each([
  { name: 'a fresh tap', expected: undefined, passed: null },
  { name: 'a roll that passes a series', expected: 7, passed: 42 },
])('$name returns from the offer and starts no read before the result (#7511)', async ({ expected, passed }) => {
  const key = queryKeys.roll.eligibleIssueIdsAll()
  queryClient.setQueryData(key, [601])
  const read = vi.fn(() => new Promise<number[]>(() => {}))
  const observer = new QueryObserver(queryClient, { queryKey: key, queryFn: read, staleTime: Infinity })
  const unsubscribe = observer.subscribe(() => {})
  const offer = { ...committed, snoozed_thread_id: passed }
  const roll = vi.fn().mockResolvedValue(offer)
  const { result, unmount } = renderHook(() => useRoll({ ...rollApi, roll }), { wrapper })
  try {
    let returned: RollResponse | undefined
    await act(async () => {
      returned = await result.current.mutate(expected)
    })
    expect(returned).toBe(offer)
    expect(roll).toHaveBeenCalledTimes(1)
    // Every other read may hang: the offer alone carries the die and event.
    expect(read).not.toHaveBeenCalled()
    expect(queryClient.getQueryData(queryKeys.roll.dieState())).toMatchObject({
      die: 6,
      last_roll: { thread_id: 42, issue_id: 601, result: 1, rolled_at: null },
    })
    await waitFor(() => expect(read).not.toHaveBeenCalled())
  } finally {
    unsubscribe()
    unmount()
    queryClient.clear()
  }
})

it('Roll Again returns from the offer and starts no read before the result (#7511, #7492)', async () => {
  const key = queryKeys.roll.eligibleIssueIdsAll()
  queryClient.setQueryData(key, [601])
  const read = vi.fn(() => new Promise<number[]>(() => {}))
  const observer = new QueryObserver(queryClient, { queryKey: key, queryFn: read, staleTime: Infinity })
  const unsubscribe = observer.subscribe(() => {})
  const reroll = vi.fn().mockResolvedValue(committed)
  const { result, unmount } = renderHook(() => useReroll({ ...rollApi, reroll }), { wrapper })
  try {
    let returned: RollResponse | undefined
    await act(async () => {
      returned = await result.current.mutate(7)
    })
    expect(returned).toBe(committed)
    expect(reroll).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(read).not.toHaveBeenCalled())
    expect(queryClient.getQueryData(queryKeys.roll.dieState())).toMatchObject({ die: 6 })
  } finally {
    unsubscribe()
    unmount()
    queryClient.clear()
  }
})
