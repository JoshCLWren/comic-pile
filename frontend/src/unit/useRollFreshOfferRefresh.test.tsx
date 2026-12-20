import type { ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClientProvider, QueryObserver } from '@tanstack/react-query'
import { expect, it, vi } from 'vitest'
import { useRoll } from '../hooks/useRoll'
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
  { name: 'fresh tap returns before refresh', expected: undefined, fresh: true },
  { name: 'passing a series waits for refresh', expected: 7, fresh: false },
])('$name', async ({ expected, fresh }) => {
  const key = queryKeys.roll.eligibleIssueIdsAll()
  const pool = [601]
  queryClient.setQueryData(key, pool)
  let release!: (ids: number[]) => void
  const pending = new Promise<number[]>((resolve) => { release = resolve })
  const read = vi.fn(() => pending)
  const observer = new QueryObserver(queryClient, { queryKey: key, queryFn: read, staleTime: Infinity })
  const unsubscribe = observer.subscribe(() => {})
  const roll = vi.fn().mockResolvedValue(committed)
  const { result, unmount } = renderHook(() => useRoll({ ...rollApi, roll }), { wrapper })
  let returned: RollResponse | undefined
  try {
    await act(async () => {
      // Start the command without making act wait for the held pool request.
      void result.current.mutate(expected).then((offer) => { returned = offer })
    })
    await waitFor(() => expect(read).toHaveBeenCalledTimes(1))
    if (fresh) await waitFor(() => expect(returned).toBe(committed))
    else expect(returned).toBeUndefined()
    expect(roll).toHaveBeenCalledTimes(1)
    release(pool)
    await waitFor(() => expect(returned).toBe(committed))
    expect(roll).toHaveBeenCalledTimes(1)
  } finally {
    release(pool)
    unsubscribe()
    unmount()
    queryClient.clear()
  }
})
