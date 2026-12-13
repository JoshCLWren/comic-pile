import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import type { PropsWithChildren } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useReplacementUndoSnapshot } from '../hooks/useReplacementUndoSnapshot'
import { queryKeys } from '../query/queryKeys'
import type { ReplacementUndoSnapshot } from '../services/api-custom-cbl'

const mocks = vi.hoisted(() => ({ replacementUndoSnapshot: vi.fn() }))
vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: { replacementUndoSnapshot: mocks.replacementUndoSnapshot },
}))

const snapshot: ReplacementUndoSnapshot = {
  listId: 9,
  snapshotId: 12,
  expectedUpdatedAt: '2026-12-08T12:00:00Z',
  sourceLabel: 'Alpha Flight',
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  function Wrapper({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
  return { client, Wrapper }
}

beforeEach(() => {
  mocks.replacementUndoSnapshot.mockReset()
})

describe('useReplacementUndoSnapshot', () => {
  it('adopts a parsed token for the exact selected list', async () => {
    mocks.replacementUndoSnapshot.mockResolvedValue(snapshot)
    const { Wrapper } = createWrapper()

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    await waitFor(() => expect(result.current.data).toEqual(snapshot))
    expect(mocks.replacementUndoSnapshot).toHaveBeenCalledWith(9)
  })

  it('rejects a token for a different list', async () => {
    mocks.replacementUndoSnapshot.mockResolvedValue({ ...snapshot, listId: 10 })
    const { Wrapper } = createWrapper()

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    await waitFor(() => expect(result.current.fetchStatus).toBe('idle'))
    expect(result.current.isSuccess).toBe(true)
    expect(result.current.data).toBeNull()
  })

  it('rejects a malformed token', async () => {
    mocks.replacementUndoSnapshot.mockResolvedValue({ ...snapshot, snapshotId: '12' })
    const { Wrapper } = createWrapper()

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    await waitFor(() => expect(result.current.fetchStatus).toBe('idle'))
    expect(result.current.isSuccess).toBe(true)
    expect(result.current.data).toBeNull()
  })

  it('returns null without fetching when no list is selected', () => {
    const { Wrapper } = createWrapper()

    const { result } = renderHook(() => useReplacementUndoSnapshot(null), { wrapper: Wrapper })

    expect(result.current.data).toBeNull()
    expect(result.current.fetchStatus).toBe('idle')
    expect(mocks.replacementUndoSnapshot).not.toHaveBeenCalled()
  })

  it('revalidates a cached token and exposes null when the server has no snapshot', async () => {
    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    const { client, Wrapper } = createWrapper()
    client.setQueryData(queryKeys.customCBLs.replacementUndo(9), snapshot)

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    expect(result.current.data).toEqual(snapshot)
    await waitFor(() => expect(result.current.data).toBeNull())
    expect(mocks.replacementUndoSnapshot).toHaveBeenCalledWith(9)
  })
})
