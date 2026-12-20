import { act, renderHook } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import {
  useCommitSeriesMapping,
  useSiblingSeriesMappingPreview,
} from '../hooks/useSiblingSeriesMapping'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import { jsonBody } from './testUtils/readingListTransport'

const PREVIEW = 'POST /api/v2/seriesMappings:preview'
const COMMIT = 'POST /api/v2/series-mapping-commits'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** Bodies of the requests sent to `route`, parsed from the wire. */
const bodiesSentTo = (route: string) => ledger.requests()
  .filter(request => `${request.method} ${request.path}` === route)
  .map(request => jsonBody<object>(request))

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

beforeEach(() => {
  ledger = installNetworkLedger(api)
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useSiblingSeriesMappingPreview', () => {
  it('returns a disabled query when required parameters are missing', () => {
    const { result } = renderHook(() => useSiblingSeriesMappingPreview(null, null, null, false), { wrapper })

    expect(result.current.data).toBeUndefined()
    expect(ledger.requests()).toHaveLength(0)
  })

  it('requests a preview with the provided parameters', async () => {
    ledger = installNetworkLedger(api, { handlers: { [PREVIEW]: () => ({ data: {
      preview_token: 'tok',
      scope: { status: 'available', scope_key: 'k', origin_issue_id: 1, series_label: 'Saga', basis: 'b' },
      provider_series: null,
      counts: { already_confirmed: 0, safe_exact_match: 0, needs_review_ambiguous: 0, needs_review_conflict: 0, unresolved: 0, excluded_special: 0 },
      rows: [],
      issued_at: 1,
      expires_at: null,
    } }) } })

    const { result } = renderHook(() => useSiblingSeriesMappingPreview(1, 'comicvine', '20764'), { wrapper })

    await act(async () => {
      await result.current.refetch()
    })

    expect(bodiesSentTo(PREVIEW)).toEqual([{
      origin_issue_id: 1,
      provider: 'comicvine',
      provider_series_external_id: '20764',
    }])
  })
})

describe('useCommitSeriesMapping', () => {
  it('commits the approved rows', async () => {
    ledger = installNetworkLedger(api, { handlers: { [COMMIT]: () => ({ data: {
      idempotency_key: 'k',
      confirmed_issue_ids: [2],
      already_confirmed_issue_ids: [],
      needs_review_issue_ids: [],
      hydration_queued_issue_ids: [],
      series_mapping: { provider: 'comicvine', external_id: '20764', status: 'confirmed', evidence_source: 'user_confirmed' },
    } }) } })

    const { result } = renderHook(() => useCommitSeriesMapping(), { wrapper })

    await act(async () => {
      await result.current.mutateAsync({
        preview_token: 'tok',
        idempotency_key: 'k',
        approved_row_ids: ['issue:2'],
      })
    })

    expect(bodiesSentTo(COMMIT)).toEqual([{
      preview_token: 'tok',
      idempotency_key: 'k',
      approved_row_ids: ['issue:2'],
    }])
  })
})
