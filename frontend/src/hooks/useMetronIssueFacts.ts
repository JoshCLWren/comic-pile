import { useQuery } from '@tanstack/react-query'
import { metronApi, type MetronIssueFacts } from '../services/api-metron'
import { queryKeys } from '../query/queryKeys'

/**
 * Metron publishing facts for one exact owned issue (#7808).
 *
 * Facts are optional metadata: a missing or failing read degrades to no
 * Metron section instead of blocking the comic's other details.
 */
export function useMetronIssueFacts(issueId: number | null | undefined) {
  const query = useQuery<MetronIssueFacts | null, Error>({
    queryKey: issueId ? queryKeys.metron.issueFacts(issueId) : [],
    queryFn: () => metronApi.getIssueFacts(issueId!),
    enabled: !!issueId,
    retry: false,
  })

  return {
    facts: query.data ?? null,
    isLoading: query.isPending,
    isError: query.isError,
  }
}
