import { useEffect } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { UseQueryOptions } from '@tanstack/react-query'
import { creatorsApi, type CreatorSummariesResponse } from '../services/creatorsApi'
import { creatorAreaFocusRefetch, creatorAreaStaleTime } from '../query/creatorVersionFreshness'
import { queryKeys } from '../query/queryKeys'

function normalizeKeys(keys: string[]): string[] {
  const seen = new Set<string>()
  const normalized: string[] = []
  for (const key of keys) {
    const trimmed = key.trim()
    if (trimmed && !seen.has(trimmed)) {
      seen.add(trimmed)
      normalized.push(trimmed)
    }
  }
  return [...normalized].sort()
}

export function canonicalCreatorKey(creatorId: number): string {
  return `creator:${creatorId}`
}

interface CreatorSummariesGate {
  /** True while a Roll is in flight or its result presentation is still settling (#7491). */
  rollPending?: boolean
}

export function useCreatorSummaries(
  keys: string[] | null | undefined,
  { rollPending = false }: CreatorSummariesGate = {},
) {
  const queryClient = useQueryClient()
  const normalized = keys && keys.length > 0 ? normalizeKeys(keys) : []
  const enabled = normalized.length > 0

  // A roll owns the browser while it runs: abort a summaries request that
  // started before the roll and keep the query idle until the result settles
  // (#7491). Cached summaries stay committed, so the creator card never
  // flashes empty.
  useEffect(() => {
    if (!rollPending) return
    void queryClient.cancelQueries({ queryKey: queryKeys.creators.summariesAll() })
  }, [rollPending, queryClient])

  const queryOptions: UseQueryOptions<CreatorSummariesResponse, Error> = {
    queryKey: queryKeys.creators.summaries(normalized),
    queryFn: ({ signal }) => creatorsApi.getSummaries(normalized, { signal }),
    enabled: enabled && !rollPending,
    staleTime: creatorAreaStaleTime(0),
    refetchOnWindowFocus: creatorAreaFocusRefetch(),
  }
  // The reader retries on idle, never while a roll is pending.
  if (rollPending) {
    queryOptions.retry = false
  }

  const { data, isPending, isError, error } = useQuery(queryOptions)

  return { data, isPending, isError, error }
}
