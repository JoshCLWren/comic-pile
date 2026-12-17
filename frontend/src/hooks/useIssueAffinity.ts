import { useContext } from 'react'
import { useQuery } from '@tanstack/react-query'
import { AuthContext } from '../contexts/AuthContext'
import { issuesApi } from '../services/api-issues'
import { queryKeys } from '../query/queryKeys'

/** Only mounted for the current Roll selection, never a candidate preview. */
export function useIssueAffinity(issueId: number) {
  const auth = useContext(AuthContext)
  return useQuery({
    queryKey: queryKeys.affinity.detail(issueId, auth?.user?.id),
    queryFn: async () => ({
      requestedIssueId: issueId,
      prediction: await issuesApi.getAffinity(issueId),
    }),
  })
}
