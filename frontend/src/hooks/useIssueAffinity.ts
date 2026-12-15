import { useQuery } from '@tanstack/react-query'
import { issuesApi } from '../services/api-issues'
import { queryKeys } from '../query/queryKeys'

/**
 * Personalized affinity estimate for one exact owned issue (#7023).
 * Disabled until the caller opts in (the panel expands on intent), so
 * mounting an identity surface never fires the query by itself.
 */
export function useIssueAffinity(issueId: number | null | undefined, enabled: boolean) {
  const queryEnabled = enabled && issueId != null
  const { data, isPending, isError, error, refetch } = useQuery({
    queryKey: queryKeys.affinity.detail(issueId ?? 0),
    queryFn: () => issuesApi.getAffinity(issueId!),
    enabled: queryEnabled,
  })

  return { data, isPending, isError, error, refetch }
}
