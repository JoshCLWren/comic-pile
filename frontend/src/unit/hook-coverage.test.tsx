import { renderHook, waitFor, act } from '@testing-library/react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { type ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <ToastContextSpy value={toast}>{children}</ToastContextSpy>
    </QueryClientProvider>
  )
  return Wrapper
}

const api = vi.hoisted(() => ({
  queueApi: { moveToPosition: vi.fn(), moveToFront: vi.fn(), moveToBack: vi.fn(), shuffle: vi.fn() },
  rollApi: { roll: vi.fn(), dismissPending: vi.fn(), setDie: vi.fn(), reroll: vi.fn(), unsnooze: vi.fn() },
  undoApi: { listSnapshots: vi.fn(), undo: vi.fn() },
  threadsApi: { listStale: vi.fn() },
  sessionApi: { getDetails: vi.fn(), getSnapshots: vi.fn() },
  migrationApi: { migrateThread: vi.fn() },
  bugReportsApi: { create: vi.fn() },
}))
const protectedApi = vi.hoisted(() => ({ rate: vi.fn(), snooze: vi.fn(), bootstrap: vi.fn() }))
vi.mock('../services/api-migration', () => ({ migrationApi: api.migrationApi }))
vi.mock('../services/api-bug-reports', () => ({ bugReportsApi: api.bugReportsApi }))
vi.mock('../services/api-threads', () => ({ threadsApi: api.threadsApi }))
vi.mock('../services/api-roll', () => ({ rollApi: api.rollApi }))
vi.mock('../services/api-queue', () => ({ queueApi: api.queueApi }))
vi.mock('../services/api-undo', () => ({ undoApi: api.undoApi }))
vi.mock('../services/api-sessions', () => ({ sessionApi: api.sessionApi }))
vi.mock('../services/api-issues', () => ({ issuesApi: { list: vi.fn(), create: vi.fn(), get: vi.fn(), markRead: vi.fn(), markUnread: vi.fn(), bulkMarkRead: vi.fn(), bulkMarkUnread: vi.fn(), move: vi.fn(), reorder: vi.fn(), delete: vi.fn(), migrateThread: vi.fn(), getReaderContext: vi.fn() } }))
vi.mock('../services/protectedRollMutationApi', () => ({ protectedRollMutationApi: protectedApi }))
const toast = createToastSpy()

import { useMoveToBack, useMoveToFront, useMoveToPosition, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks/useRate'
import { useDismissPending, useReroll, useRoll, useSetDie, useUnsnooze } from '../hooks/useRoll'
import { useSessionDetails, useSessionSnapshots } from '../hooks/useSession'
import { useSnapshots, useUndo } from '../hooks/useUndo'
import {
  clearAllRollPendingSelections,
  clearRollPendingSelection,
  seedRollPendingSelectionFromOffer,
  useRollPendingSelection,
} from '../state/rollPendingSelection'
import { useStaleThreads } from '../hooks/useThread'

beforeEach(() => {
  vi.clearAllMocks()
  Object.values(api).forEach((group) => Object.values(group).forEach((fn) => fn.mockResolvedValue({})))
  protectedApi.rate.mockResolvedValue({
    id: 1,
    title: 'Test',
    issues_remaining: 1,
    total_issues: 1,
    queue_position: 1,
    status: 'active',
    is_blocked: false,
    blocking_reasons: [],
    created_at: '2026-08-09T00:00:00Z',
  })
  api.rollApi.roll.mockResolvedValue({ result: 4 })
})

describe('mutation hook success and failure paths', () => {
  it('runs queue and rating mutations', async () => {
    const position = renderHook(() => useMoveToPosition(), { wrapper: createWrapper() }); await act(async () => await position.result.current.mutate({ id: 1, position: 2 }))
    const front = renderHook(() => useMoveToFront(), { wrapper: createWrapper() }); await act(async () => await front.result.current.mutate(1))
    const back = renderHook(() => useMoveToBack(), { wrapper: createWrapper() }); await act(async () => await back.result.current.mutate(1))
    const shuffle = renderHook(() => useShuffleQueue(), { wrapper: createWrapper() }); await act(async () => await shuffle.result.current.mutate())
    expect(front.result.current.isError).toBe(false)
    const rate = renderHook(() => useRate(), { wrapper: createWrapper() })
    await act(async () => await rate.result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
    expect(protectedApi.rate).toHaveBeenCalled()
  })

  it('sets error state and rethrows mutation failures', async () => {
    api.queueApi.moveToFront.mockRejectedValueOnce(new Error('bad'))
    const { result } = renderHook(() => useMoveToFront(), { wrapper: createWrapper() })
    await act(async () => {
      await expect(result.current.mutate(1)).rejects.toThrow('bad')
    })
    expect(result.current.isPending).toBe(false)
    await waitFor(() => expect(result.current.isError).toBe(true))

    api.queueApi.moveToBack.mockRejectedValueOnce(new Error('back failed'))
    const back = renderHook(() => useMoveToBack(), { wrapper: createWrapper() })
    await act(async () => expect(back.result.current.mutate(1)).rejects.toThrow('back failed'))
    api.queueApi.moveToPosition.mockRejectedValueOnce(new Error('position failed'))
    const position = renderHook(() => useMoveToPosition(), { wrapper: createWrapper() })
    await act(async () => expect(position.result.current.mutate({ id: 1, position: 2 })).rejects.toThrow('position failed'))
    api.queueApi.shuffle.mockRejectedValueOnce(new Error('shuffle failed'))
    const shuffle = renderHook(() => useShuffleQueue(), { wrapper: createWrapper() })
    await act(async () => expect(shuffle.result.current.mutate()).rejects.toThrow('shuffle failed'))
    protectedApi.rate.mockRejectedValueOnce(new Error('rate failed'))
    const rate = renderHook(() => useRate(), { wrapper: createWrapper() })
    await act(async () => expect(rate.result.current.mutate({ thread_id: 1, rating: 1, issue_id: 1, source: 'roll_offer' })).rejects.toThrow('rate failed'))
  })

  it('runs roll mutations', async () => {
    const roll = renderHook(() => useRoll(), { wrapper: createWrapper() }); await act(async () => await roll.result.current.mutate())
    const dismiss = renderHook(() => useDismissPending(), { wrapper: createWrapper() }); await act(async () => await dismiss.result.current.mutate())
    const setDie = renderHook(() => useSetDie(), { wrapper: createWrapper() }); await act(async () => await setDie.result.current.mutate(6))
    const reroll = renderHook(() => useReroll(), { wrapper: createWrapper() }); await act(async () => await reroll.result.current.mutate())
    const unsnooze = renderHook(() => useUnsnooze(), { wrapper: createWrapper() }); await act(async () => await unsnooze.result.current.mutate(8))
    expect(api.rollApi.unsnooze).toHaveBeenCalledWith(8)
    expect(roll.result.current.isError).toBe(false)
    api.rollApi.reroll.mockRejectedValueOnce(new Error('fail'))
    const failed = renderHook(() => useReroll(), { wrapper: createWrapper() })
    await act(async () => {
      await expect(failed.result.current.mutate()).rejects.toThrow('fail')
    })
    expect(failed.result.current.isPending).toBe(false)
    await waitFor(() => expect(failed.result.current.isError).toBe(true))

    api.rollApi.roll.mockRejectedValueOnce(new Error('roll failed'))
    const failedRoll = renderHook(() => useRoll(), { wrapper: createWrapper() })
    await act(async () => expect(failedRoll.result.current.mutate()).rejects.toThrow('roll failed'))
    api.rollApi.dismissPending.mockRejectedValueOnce(new Error('dismiss failed'))
    const failedDismiss = renderHook(() => useDismissPending(), { wrapper: createWrapper() })
    await act(async () => expect(failedDismiss.result.current.mutate()).rejects.toThrow('dismiss failed'))
    api.rollApi.setDie.mockRejectedValueOnce(new Error('die failed'))
    const failedDie = renderHook(() => useSetDie(), { wrapper: createWrapper() })
    await act(async () => expect(failedDie.result.current.mutate(6)).rejects.toThrow('die failed'))
  })
})

describe('data hooks', () => {
  it('loads snapshots', async () => {
    api.undoApi.listSnapshots.mockResolvedValue({ snapshots: [] })
    const snapshots = renderHook(() => useSnapshots(1), { wrapper: createWrapper() })
    await waitFor(() => expect(snapshots.result.current.data).toEqual({ snapshots: [] }))
    const empty = renderHook(() => useSnapshots(null), { wrapper: createWrapper() })
    expect(empty.result.current.data).toBeNull()

    api.undoApi.listSnapshots.mockRejectedValueOnce(new Error('snapshots failed'))
    const failedSnapshots = renderHook(() => useSnapshots(2), { wrapper: createWrapper() })
    await waitFor(() => expect(failedSnapshots.result.current.isError).toBe(true))
  })

  it('loads session details from the v2 resource', async () => {
    api.sessionApi.getDetails.mockResolvedValue({ session_id: 1 })
    const details = renderHook(() => useSessionDetails(1), { wrapper: createWrapper() })
    await waitFor(() => expect(details.result.current.data).toEqual({ session_id: 1 }))
    expect(api.sessionApi.getDetails).toHaveBeenCalledWith(1)
    api.sessionApi.getDetails.mockRejectedValueOnce('details failed')
    const failed = renderHook(() => useSessionDetails(2), { wrapper: createWrapper() })
    await waitFor(() => expect(failed.result.current.isError).toBe(true))
    expect(failed.result.current.error?.message).toBe('Failed to fetch session details')
    const noDetails = renderHook(() => useSessionDetails(null), { wrapper: createWrapper() })
    expect(noDetails.result.current.isPending).toBe(false)
  })

  it('loads session snapshots and handles undo', async () => {
    api.sessionApi.getSnapshots.mockResolvedValue({ snapshots: [] })
    const snapshots = renderHook(() => useSessionSnapshots(1), { wrapper: createWrapper() })
    await waitFor(() => expect(snapshots.result.current.data).toEqual({ snapshots: [] }))
    api.undoApi.undo.mockResolvedValue(undefined)
    const undo = renderHook(() => useUndo(), { wrapper: createWrapper() })
    await act(async () => await undo.result.current.mutate({ sessionId: 1, snapshotId: 2 }))

    api.undoApi.undo.mockRejectedValueOnce(new Error('undo failed'))
    const failedUndo = renderHook(() => useUndo(), { wrapper: createWrapper() })
    await act(async () => expect(failedUndo.result.current.mutate({ sessionId: 1, snapshotId: 2 })).rejects.toThrow('undo failed'))
  })

  it('covers session error and empty-id branches', async () => {
    api.sessionApi.getDetails.mockRejectedValueOnce('details failed')
    const details = renderHook(() => useSessionDetails(9), { wrapper: createWrapper() })
    await waitFor(() => expect(details.result.current.isError).toBe(true))
    api.sessionApi.getSnapshots.mockRejectedValueOnce('snapshots failed')
    const snapshots = renderHook(() => useSessionSnapshots(9), { wrapper: createWrapper() })
    await waitFor(() => expect(snapshots.result.current.isError).toBe(true))
    const emptySnapshots = renderHook(() => useSessionSnapshots(null), { wrapper: createWrapper() })
    expect(emptySnapshots.result.current.isPending).toBe(false)
  })

  it('ignores snapshots that resolve after unmount', async () => {
    let resolveSnapshots!: (value: unknown) => void
    api.undoApi.listSnapshots.mockImplementationOnce(() => new Promise((resolve) => { resolveSnapshots = resolve }))
    const snapshots = renderHook(() => useSnapshots(44), { wrapper: createWrapper() })
    snapshots.unmount()
    await act(async () => resolveSnapshots({ snapshots: [{ id: 44 }] }))
  })

  it('covers browser-owned pending selection restore, mismatch, and clear paths', async () => {
    clearAllRollPendingSelections()
    const hook = renderHook(() => useRollPendingSelection(1), { wrapper: createWrapper() })
    expect(hook.result.current).toBeNull()

    act(() => {
      seedRollPendingSelectionFromOffer(1, { thread_id: 42, issue_id: 100, title: 'Saga', result: 3 })
    })
    expect(hook.result.current).toMatchObject({ threadId: 42, issueId: 100, title: 'Saga', result: 3 })

    // A clear for a different issue leaves the selection intact.
    act(() => {
      clearRollPendingSelection(1, { threadId: 42, issueId: 999 })
    })
    expect(hook.result.current?.threadId).toBe(42)

    act(() => {
      clearRollPendingSelection(1, { threadId: 42, issueId: 100 })
    })
    expect(hook.result.current).toBeNull()

    // Another reader never sees this selection.
    seedRollPendingSelectionFromOffer(1, { thread_id: 42, issue_id: 100 })
    const other = renderHook(() => useRollPendingSelection(2), { wrapper: createWrapper() })
    expect(other.result.current).toBeNull()
    clearAllRollPendingSelections()
  })

  it('covers stale thread error path', async () => {
    api.threadsApi.listStale.mockRejectedValueOnce(new Error('stale fetch failed'))
    const stale = renderHook(() => useStaleThreads(), { wrapper: createWrapper() })
    await waitFor(() => expect(stale.result.current.isError).toBe(true))
  })
})