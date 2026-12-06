import { useCallback } from 'react'
import { useQuery } from '@tanstack/react-query'
import { comicVineApi } from '../services/api-comicvine'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { queryKeys } from '../query/queryKeys'

interface ComicVineIssueIntelligenceState {
  metadata: ComicVineIssueIntelligence | null
  isLoading: boolean
  isError: boolean
  error: Error | null
  refetch: () => Promise<ComicVineIssueIntelligence | null>
}

export function useComicVineIssueIntelligence(
  issueId: number | null | undefined,
  options?: { enabled?: boolean; includeRelated?: boolean; identity?: string | null },
): ComicVineIssueIntelligenceState {
  const enabled = !!issueId && (options?.enabled ?? true)
  const includeRelated = options?.includeRelated === true
  const queryOptions: {
    queryKey: readonly unknown[]
    queryFn: () => Promise<ComicVineIssueIntelligence | null>
    enabled: boolean
    retry?: false
  } = {
    queryKey: issueId ? (includeRelated ? [...queryKeys.comicVine.issueIntelligence(issueId), 'related', options?.identity ?? null] : queryKeys.comicVine.issueIntelligence(issueId)) : [],
    queryFn: () => includeRelated ? comicVineApi.getIssueIntelligence(issueId!, true) : comicVineApi.getIssueIntelligence(issueId!),
    enabled,
  }
  // Related discovery is an opt-in read with its own 60s budget. The shared
  // outage-aware retry policy would multiply one genuine failure into minutes
  // of silent spinner; the Rate workspace provides an explicit Retry action
  // that surfaces a truthful error instead (#6194). The ordinary intelligence
  // read keeps the shared retry policy.
  if (includeRelated) {
    queryOptions.retry = false
  }
  const { data, isPending, isError, error, refetch: queryRefetch } = useQuery(queryOptions)

  // Expose an awaitable refetch and its latest value so the exact-issue
  // hydration contract can render persisted credits only after the scoped
  // re-read settles. There is no polling timer to re-arm (#5841).
  const refetch = useCallback(async () => {
    const result = await queryRefetch()
    return result.data ?? null
  }, [queryRefetch])

  return {
    metadata: data ?? null,
    isLoading: isPending,
    isError,
    error,
    refetch,
  }
}
