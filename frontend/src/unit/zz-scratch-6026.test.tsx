import { renderHook, act, waitFor } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useEffect } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPageHandlers } from '../pages/RollPage/useRollPageHandlers'
import { queryKeys } from '../query/queryKeys'
import { createAppQueryClient } from '../query/queryClient'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollPageState, RollPageStateSetters } from '../pages/RollPage/useRollPageState'

const client = createAppQueryClient()
const wrapper = ({ children }: { children: ReactNode }) => (
  <QueryClientProvider client={client}>{children}</QueryClientProvider>
)

describe('scratch', () => {
  beforeEach(() => {
    client.clear()
    writeRollSnoozes([42])
  })

  it('updates bootstrap subscriber after undo', async () => {
    const bootstrap = renderHook(
      () => useQuery({
        queryKey: queryKeys.roll.bootstrap(),
        queryFn: async () => ({ snoozed: readRollSnoozes() }),
      }),
      { wrapper },
    )
    await waitFor(() => expect(bootstrap.result.current.data).toEqual({ snoozed: [42] }))

    const handlers = renderHook(
      () => useRollPageHandlers({
        state: {} as RollPageState & RollPageStateSetters,
        bootstrap: { session_id: 7 } as never,
        rating: {
          lastRated: { title: 'Daredevil', issueNumber: '168', rating: 3.5, threadId: 42 },
          enterRatingView: vi.fn(),
          clearLastRated: vi.fn(),
        },
        refetchBootstrap: vi.fn(),
        refetchUndoSnapshots: vi.fn().mockResolvedValue({ data: { snapshots: [{ id: 5, description: 'Rated' }] } }),
        undo: { mutate: vi.fn().mockResolvedValue(undefined) },
        queryClient: client,
        showToast: vi.fn(),
      }),
      { wrapper },
    )

    await act(async () => {
      await handlers.result.current.handleUndoRating()
    })

    console.log('cookie', readRollSnoozes())
    console.log('data', bootstrap.result.current.data)
    await waitFor(() => expect(bootstrap.result.current.data).toEqual({ snoozed: [] }))
  })
})
