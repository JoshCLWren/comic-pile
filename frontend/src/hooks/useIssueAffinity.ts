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
export function useIssueAffinity(issueId: number | null, { rollPending = false }: IssueAffinityGate = {}) {
  const auth = useContext(AuthContext)
  const queryClient = useQueryClient()

  // The prediction is heavy and the roll path must stay fast: cancel an
  // in-flight affinity request when a roll starts and keep the query idle
  // until the result settles (#7491). TanStack's abort signal is deliberately
  // not consumed here: on a reader switch the old query loses its observer,
  // and a consumed signal would abort that request instead of caching its
  // late result for the previous reader (#7023).
  useEffect(() => {
    if (!rollPending) return
    void queryClient.cancelQueries({ queryKey: queryKeys.affinity.all })
  }, [rollPending, queryClient])

  const queryOptions: UseQueryOptions<
    { requestedIssueId: number; prediction: IssueAffinityResponse },
    Error
  > = {
    queryKey: queryKeys.affinity.detail(issueId ?? 0, auth?.user?.id),
    queryFn: async () => {
      if (issueId == null) throw new Error('affinity query ran without an issue id')
      return {
        requestedIssueId: issueId,
        prediction: await issuesApi.getAffinity(issueId),
      }
    },
    enabled: issueId != null && !rollPending,
  }
  // The reader retries on idle, never while a roll is pending.
  if (rollPending) {
    queryOptions.retry = false
  }
  return useQuery(queryOptions)
}
