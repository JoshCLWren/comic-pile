import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { useReaderProgressCrossTabSync } from '../hooks/useReaderProgressCrossTabSync'
import { notifyReaderProgressChanged } from '../query/crossTabDataSync'
import {
  invalidateAfterMappingRecovery,
  invalidateAfterRecoveryUndo,
} from '../query/recoveryCacheEffects'
import { queryKeys } from '../query/queryKeys'

/** Mirrors the browser API: one channel per tab, delivered to every other tab. */
class FakeBroadcastChannel {
  static channels = new Set<FakeBroadcastChannel>()

  readonly name: string
  private readonly listeners = new Set<(event: MessageEvent<unknown>) => void>()

  constructor(name: string) {
    this.name = name
    FakeBroadcastChannel.channels.add(this)
  }

  addEventListener(type: string, listener: (event: MessageEvent<unknown>) => void): void {
    if (type === 'message') this.listeners.add(listener)
  }

  removeEventListener(type: string, listener: (event: MessageEvent<unknown>) => void): void {
    if (type === 'message') this.listeners.delete(listener)
  }

  postMessage(data: unknown): void {
    for (const channel of FakeBroadcastChannel.channels) {
      if (channel === this || channel.name !== this.name) continue
      for (const listener of [...channel.listeners]) {
        // SAFETY: the fake mirrors the browser API by delivering the payload as event.data.
        listener({ data } as MessageEvent<unknown>)
      }
    }
  }

  close(): void {
    FakeBroadcastChannel.channels.delete(this)
    this.listeners.clear()
  }

  static reset(): void {
    FakeBroadcastChannel.channels.clear()
  }
}

function wrapper(client: QueryClient) {
  return ({ children }: PropsWithChildren) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
}

beforeEach(() => {
  FakeBroadcastChannel.reset()
  vi.stubGlobal('BroadcastChannel', FakeBroadcastChannel)
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('reconciles Roll, Queue, list reader and History after another tab commits progress', async () => {
  const client = new QueryClient()
  const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()
  const cancelQueries = vi.spyOn(client, 'cancelQueries').mockResolvedValue()
  const fetchQuery = vi.spyOn(client, 'fetchQuery')
  const prefetchQuery = vi.spyOn(client, 'prefetchQuery')
  renderHook(() => useReaderProgressCrossTabSync(), { wrapper: wrapper(client) })

  await act(async () => {
    const otherTab = new BroadcastChannel('comic-pile-data')
    otherTab.postMessage({ type: 'reader-progress-changed', senderId: 'other-tab' })
    otherTab.close()
    await Promise.resolve()
  })

  await waitFor(() =>
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
  )
  for (const key of [
    queryKeys.queue.all,
    queryKeys.customCBLs.all,
    queryKeys.activity.all,
    queryKeys.readerStats.all,
    queryKeys.issueCards.all,
    queryKeys.thread.all,
    queryKeys.dependencies.all,
    queryKeys.readerContext.all,
    queryKeys.completed.pages(),
    queryKeys.session.all,
  ]) {
    expect(invalidateQueries).toHaveBeenCalledWith(
      expect.objectContaining({ queryKey: key }),
    )
  }
  // One prefix-level invalidation pass: no per-row fetch and no new fetch hook.
  // The first cancel discards active no-data fetches for the refreshed
  // prefixes; the second cancels affinity estimates, which
  // refreshIssueAffinity then invalidates because another tab's committed
  // progress can refit them from the changed rating history.
  expect(cancelQueries).toHaveBeenCalledTimes(2)
  expect(cancelQueries).toHaveBeenCalledWith({ predicate: expect.any(Function) })
  expect(cancelQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
  expect(invalidateQueries).toHaveBeenCalledWith({ queryKey: queryKeys.affinity.all })
  expect(fetchQuery).not.toHaveBeenCalled()
  expect(prefetchQuery).not.toHaveBeenCalled()
  const keys = invalidateQueries.mock.calls.map(([filters]) => filters?.queryKey)
  expect(keys.every((key) => key === undefined || key.length <= 2)).toBe(true)
})

it('ignores its own broadcast and unrelated changes', async () => {
  const client = new QueryClient()
  const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()
  vi.spyOn(client, 'cancelQueries').mockResolvedValue()
  renderHook(() => useReaderProgressCrossTabSync(), { wrapper: wrapper(client) })

  await act(async () => {
    // Same-tab announcement: the sender id must be filtered out.
    notifyReaderProgressChanged()
    const otherTab = new BroadcastChannel('comic-pile-data')
    otherTab.postMessage({ type: 'reading-plans-changed', senderId: 'other-tab' })
    otherTab.close()
    await Promise.resolve()
  })

  expect(invalidateQueries).not.toHaveBeenCalled()
})

it('does not subscribe while disabled', async () => {
  const client = new QueryClient()
  const invalidateQueries = vi.spyOn(client, 'invalidateQueries').mockResolvedValue()
  vi.spyOn(client, 'cancelQueries').mockResolvedValue()
  renderHook(() => useReaderProgressCrossTabSync(false), { wrapper: wrapper(client) })

  await act(async () => {
    const otherTab = new BroadcastChannel('comic-pile-data')
    otherTab.postMessage({ type: 'reader-progress-changed', senderId: 'other-tab' })
    otherTab.close()
    await Promise.resolve()
  })

  expect(invalidateQueries).not.toHaveBeenCalled()
})

it('announces committed reader progress on the shared data channel', () => {
  const observed: unknown[] = []
  const observer = new BroadcastChannel('comic-pile-data')
  observer.addEventListener('message', (event: MessageEvent<unknown>) => {
    observed.push(event.data)
  })

  notifyReaderProgressChanged()
  observer.close()

  expect(observed).toEqual([
    expect.objectContaining({ type: 'reader-progress-changed' }),
  ])
})

it('announces mapping and undo recoveries once, not their internal invalidations', async () => {
  const observed: unknown[] = []
  const observer = new BroadcastChannel('comic-pile-data')
  observer.addEventListener('message', (event: MessageEvent<unknown>) => {
    observed.push(event.data)
  })
  const client = new QueryClient()
  vi.spyOn(client, 'cancelQueries').mockResolvedValue()
  vi.spyOn(client, 'invalidateQueries').mockResolvedValue()
  vi.spyOn(client, 'resetQueries').mockResolvedValue()

  await invalidateAfterMappingRecovery(client)
  await invalidateAfterRecoveryUndo(client)
  observer.close()

  expect(observed).toEqual([
    expect.objectContaining({ type: 'reader-progress-changed' }),
    expect.objectContaining({ type: 'reader-progress-changed' }),
  ])
})
