import { useContext, useEffect } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { UseQueryOptions } from '@tanstack/react-query'
import { AuthContext } from '../contexts/AuthContext'
import { issuesApi, type IssueAffinityResponse } from '../services/api-issues'
import { queryKeys } from '../query/queryKeys'

interface IssueAffinityGate {
  /** True while a Roll is in flight or its result presentation is still settling (#7491). */
  rollPending?: boolean
}

/** Only mounted for the current Roll selection, never a candidate preview. */
export function useIssueAffinity(issueId: number, { rollPending = false }: IssueAffinityGate = {}) {
  const auth = useContext(AuthContext)
  const queryClient = useQueryClient()

  // The prediction is heavy and the roll path must stay fast: abort an
  // in-flight affinity request when a roll starts and keep the query idle
  // until the result settles (#7491).
  useEffect(() => {
    if (!rollPending) return
    void queryClient.cancelQueries({ queryKey: queryKeys.affinity.all })
  }, [rollPending, queryClient])

  const queryOptions: UseQueryOptions<
    { requestedIssueId: number; prediction: IssueAffinityResponse },
    Error
  > = {
    queryKey: queryKeys.affinity.detail(issueId, auth?.user?.id),
    queryFn: async ({ signal }) => ({
      requestedIssueId: issueId,
      prediction: await issuesApi.getAffinity(issueId, { signal }),
    }),
    enabled: !rollPending,
  }
  // The reader retries on idle, never while a roll is pending.
  if (rollPending) {
    queryOptions.retry = false
  }
  return useQuery(queryOptions)
}
