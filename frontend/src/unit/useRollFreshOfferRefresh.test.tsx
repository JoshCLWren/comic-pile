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

/** An active eligible-pool observer whose next read never resolves on its own. */
function holdEligiblePoolRead() {
  const key = queryKeys.roll.eligibleIssueIdsAll()
  queryClient.setQueryData(key, [601])
  let release!: (ids: number[]) => void
  const pending = new Promise<number[]>((resolve) => { release = resolve })
  const read = vi.fn(() => pending)
  const observer = new QueryObserver(queryClient, { queryKey: key, queryFn: read, staleTime: Infinity })
  const unsubscribe = observer.subscribe(() => {})
  return {
    read,
    release: () => release([601]),
    stop: () => {
      unsubscribe()
      queryClient.clear()
    },
  }
}

it('a roll returns before the pool refresh resolves (#7492)', async () => {
  const held = holdEligiblePoolRead()
  const roll = vi.fn().mockResolvedValue(committed)
  const { result, unmount } = renderHook(() => useRoll({ ...rollApi, roll }), { wrapper })
  try {
    let returned: RollResponse | undefined
    await act(async () => {
      // Start the command without making act wait for the held pool request.
      void result.current.mutate(7).then((offer) => { returned = offer })
    })
    // The offer result is available while the pool read is still held.
    await waitFor(() => expect(returned).toBe(committed))
    expect(held.read).toHaveBeenCalled()
    expect(roll).toHaveBeenCalledTimes(1)
  } finally {
    held.release()
    unmount()
    held.stop()
  }
})

it('Roll Again returns before the pool refresh resolves (#7492)', async () => {
  const held = holdEligiblePoolRead()
  const reroll = vi.fn().mockResolvedValue(committed)
  const { result, unmount } = renderHook(() => useReroll({ ...rollApi, reroll }), { wrapper })
  try {
    let returned: RollResponse | undefined
    await act(async () => {
      void result.current.mutate(7).then((offer) => { returned = offer })
    })
    await waitFor(() => expect(returned).toBe(committed))
    expect(held.read).toHaveBeenCalled()
    expect(reroll).toHaveBeenCalledTimes(1)
  } finally {
    held.release()
    unmount()
    held.stop()
  }
})
