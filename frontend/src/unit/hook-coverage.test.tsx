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
const bootstrapApi = vi.hoisted(() => ({ get: vi.fn() }))
vi.mock('../services/api-migration', () => ({ migrationApi: api.migrationApi }))
vi.mock('../services/api-bug-reports', () => ({ bugReportsApi: api.bugReportsApi }))
vi.mock('../services/api-threads', () => ({ threadsApi: api.threadsApi }))
vi.mock('../services/api-roll', () => ({ rollApi: api.rollApi }))
vi.mock('../services/api-queue', () => ({ queueApi: api.queueApi }))
vi.mock('../services/api-undo', () => ({ undoApi: api.undoApi }))
vi.mock('../services/api-sessions', () => ({ sessionApi: api.sessionApi }))
vi.mock('../services/api-issues', () => ({ issuesApi: { list: vi.fn(), create: vi.fn(), get: vi.fn(), markRead: vi.fn(), markUnread: vi.fn(), bulkMarkRead: vi.fn(), bulkMarkUnread: vi.fn(), move: vi.fn(), reorder: vi.fn(), delete: vi.fn(), migrateThread: vi.fn(), getReaderContext: vi.fn() } }))
vi.mock('../services/protectedRollMutationApi', () => ({ protectedRollMutationApi: protectedApi }))
vi.mock('../services/rollBootstrapApi', () => ({ rollBootstrapApi: bootstrapApi }))
const toast = createToastSpy()

import { useMoveToBack, useMoveToFront, useMoveToPosition, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks/useRate'
import { useDismissPending, useReroll, useRoll, useSetDie, useUnsnooze } from '../hooks/useRoll'
import { useSessionDetails, useSessionSnapshots } from '../hooks/useSession'
import { useSnapshots, useUndo } from '../hooks/useUndo'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { useStaleThreads } from '../hooks/useThread'
import {
  useCreateDependency,
  useDeleteDependency,
  useUpdateDependency,
  type DependencyListApi,
} from '../hooks/useDependencies'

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
  bootstrapApi.get.mockResolvedValue({})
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

  it('covers dependency mutation cache-invalidation with and without a thread', async () => {
    const dependencyApi: DependencyListApi = {
      listThreadDependencies: vi.fn().mockResolvedValue({ blocking: [], blocked_by: [] }),
      listBlockedThreadIds: vi.fn().mockResolvedValue([]),
      createDependency: vi.fn().mockResolvedValue({}),
      deleteDependency: vi.fn().mockResolvedValue(undefined),
      updateDependency: vi.fn().mockResolvedValue({}),
    }
    const payload = { sourceType: 'thread' as const, sourceId: 1, targetType: 'thread' as const, targetId: 2 }

    const createWithThread = renderHook(() => useCreateDependency(1, dependencyApi), { wrapper: createWrapper() })
    await act(async () => await createWithThread.result.current.mutateAsync(payload))
    const createWithoutThread = renderHook(() => useCreateDependency(undefined, dependencyApi), { wrapper: createWrapper() })
    await act(async () => await createWithoutThread.result.current.mutateAsync(payload))

    const deleteWithThread = renderHook(() => useDeleteDependency(1, dependencyApi), { wrapper: createWrapper() })
    await act(async () => await deleteWithThread.result.current.mutateAsync(3))
    const deleteWithoutThread = renderHook(() => useDeleteDependency(undefined, dependencyApi), { wrapper: createWrapper() })
    await act(async () => await deleteWithoutThread.result.current.mutateAsync(4))

    const updateWithoutThread = renderHook(() => useUpdateDependency(undefined, dependencyApi), { wrapper: createWrapper() })
    await act(async () => await updateWithoutThread.result.current.mutateAsync({ dependencyId: 3, note: null }))

    expect(dependencyApi.deleteDependency).toHaveBeenCalledWith(3)
    expect(dependencyApi.deleteDependency).toHaveBeenCalledWith(4)
    expect(dependencyApi.updateDependency).toHaveBeenCalledWith(3, null)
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

  it('covers roll bootstrap success, error, and refetch paths', async () => {
    const initialData = {
      session_id: 1,
      user_id: 1,
      current_die: 6,
      manual_die: null,
      pending_thread_id: null,
      last_rolled_result: null,
      active_thread: null,
      roll_pool: [],
      snoozed_threads: [],
      snoozed_count: 0,
    }
    bootstrapApi.get.mockResolvedValue(initialData)
    const hook = renderHook(() => useRollBootstrap(), { wrapper: createWrapper() })
    expect(hook.result.current.isPending).toBe(true)
    await waitFor(() => {
      expect(hook.result.current.isPending).toBe(false)
      expect(hook.result.current.data).toEqual(initialData)
    })

    const refetchData = { ...initialData, current_die: 8, roll_pool: [{ id: 1, title: 'Test' }] }
    bootstrapApi.get.mockResolvedValueOnce(refetchData)
    let refetchResult: unknown
    await act(async () => { refetchResult = await hook.result.current.refetch() })
    expect(refetchResult).toEqual(refetchData)
    await waitFor(() => {
      expect(hook.result.current.data).toEqual(refetchData)
    })

    bootstrapApi.get.mockRejectedValueOnce(new Error('bootstrap failed'))
    const failedHook = renderHook(() => useRollBootstrap(), { wrapper: createWrapper() })
    await waitFor(() => {
      expect(failedHook.result.current.isError).toBe(true)
      expect(failedHook.result.current.error).toBeInstanceOf(Error)
      expect(failedHook.result.current.error?.message).toBe('bootstrap failed')
    })

    bootstrapApi.get.mockRejectedValueOnce('string error')
    const stringHook = renderHook(() => useRollBootstrap(), { wrapper: createWrapper() })
    await waitFor(() => {
      expect(stringHook.result.current.isError).toBe(true)
      expect(stringHook.result.current.error?.message).toBe('Failed to fetch roll bootstrap')
    })
  })

  it('covers stale thread error path', async () => {
    api.threadsApi.listStale.mockRejectedValueOnce(new Error('stale fetch failed'))
    const stale = renderHook(() => useStaleThreads(), { wrapper: createWrapper() })
    await waitFor(() => expect(stale.result.current.isError).toBe(true))
  })
})