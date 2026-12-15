import { useQuery } from '@tanstack/react-query'
import { issuesApi } from '../services/api-issues'
import { queryKeys } from '../query/queryKeys'

/** Personalized affinity estimate for one exact owned issue (#7023). */
export function useIssueAffinity(issueId: number | null | undefined) {
  const enabled = issueId != null
  const { data, isPending, isError, error, refetch } = useQuery({
    queryKey: queryKeys.affinity.detail(issueId ?? 0),
    queryFn: () => issuesApi.getAffinity(issueId!),
    enabled,
  })

  return { data, isPending, isError, error, refetch }
}
