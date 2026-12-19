import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { useCreatorTeamChemistry } from '../hooks/useCreatorTeamChemistry'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { CreatorTeamChemistryResponse } from '../types/index'

const CHEMISTRY = 'GET /api/v2/creators/team-chemistry'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

const chemistryReads = () => ledger.requests().filter(request => `${request.method} ${request.path}` === CHEMISTRY)

function makeResponse(): CreatorTeamChemistryResponse {
  return {
    pairs: [],
    pairs_total: 0,
    min_shared_team_sample: 3,
    max_ranked_pairs: 10,
    coverage: {
      rated_issues_total: 0,
      rated_issues_with_creator_metadata: 0,
      ratings_complete: true,
    },
  }
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

beforeEach(() => {
  ledger = installNetworkLedger(api, { handlers: { [CHEMISTRY]: () => ({ data: makeResponse() }) } })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useCreatorTeamChemistry', () => {
  it('fetches through the canonical query key once enabled', async () => {
    const { result } = renderHook(() => useCreatorTeamChemistry(), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(chemistryReads()).toHaveLength(1)
    expect(result.current.data?.min_shared_team_sample).toBe(3)
    expect(result.current.isError).toBe(false)
  })

  it('stays disabled when the caller disables it', async () => {
    const { result } = renderHook(() => useCreatorTeamChemistry(false), {
      wrapper: createWrapper(),
    })

    expect(result.current.isPending).toBe(true)
    expect(chemistryReads()).toHaveLength(0)
  })
})
