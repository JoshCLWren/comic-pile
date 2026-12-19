import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { useReplacementUndoSnapshot } from '../hooks/useReplacementUndoSnapshot'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import type { ReplacementUndoSnapshot } from '../services/api-custom-cbl'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'

const LATEST = 'GET /api/v2/reading-lists/9/replacement-snapshots/latest'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let latestAnswer: () => LedgerResponse

/** Latest-snapshot requests the hook sent. */
const latestRequests = () => ledger.requests().filter(request => `${request.method} ${request.path}` === LATEST)

/** Wire body the server returns for a replacement snapshot; `snapshot_id` may be malformed on purpose. */
interface SnapshotWire {
  snapshot_id: number | string
  expected_updated_at: string
  source_label: string
}

/** Build the server's replacement snapshot body, overriding selected fields. */
function wire(fields: Partial<SnapshotWire> = {}): SnapshotWire {
  return {
    snapshot_id: snapshot.snapshotId,
    expected_updated_at: snapshot.expectedUpdatedAt,
    source_label: snapshot.sourceLabel,
    ...fields,
  }
}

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
  latestAnswer = () => ({ data: wire() })
  ledger = installNetworkLedger(api, { handlers: { [LATEST]: () => latestAnswer() } })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useReplacementUndoSnapshot', () => {
  it('adopts a parsed token for the exact selected list', async () => {
    const { Wrapper } = createWrapper()

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    await waitFor(() => expect(result.current.data).toEqual(snapshot))
    expect(latestRequests()).toHaveLength(1)
  })

  it('never exposes a cached token that belongs to a different list', async () => {
    latestAnswer = () => ({ status: 404 })
    const { client, Wrapper } = createWrapper()
    client.setQueryData(queryKeys.customCBLs.replacementUndo(9), { ...snapshot, listId: 10 })

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    expect(result.current.data).toBeNull()
    await waitFor(() => expect(result.current.fetchStatus).toBe('idle'))
    expect(result.current.isSuccess).toBe(true)
    expect(result.current.data).toBeNull()
    expect(latestRequests()).toHaveLength(1)
  })

  it('rejects a malformed token', async () => {
    latestAnswer = () => ({ data: wire({ snapshot_id: '12' }) })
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
    expect(ledger.requests()).toEqual([])
  })

  it('revalidates a cached token and exposes null when the server has no snapshot', async () => {
    latestAnswer = () => ({ status: 404 })
    const { client, Wrapper } = createWrapper()
    client.setQueryData(queryKeys.customCBLs.replacementUndo(9), snapshot)

    const { result } = renderHook(() => useReplacementUndoSnapshot(9), { wrapper: Wrapper })

    expect(result.current.data).toEqual(snapshot)
    await waitFor(() => expect(result.current.data).toBeNull())
    expect(latestRequests()).toHaveLength(1)
  })
})
