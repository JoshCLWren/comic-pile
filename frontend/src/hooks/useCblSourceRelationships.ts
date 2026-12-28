import { useQuery } from '@tanstack/react-query'
import { cblSourcesApi } from '../services/api-cbl-sources'
import { queryKeys } from '../query/queryKeys'

/**
 * Read the reader's existing Reading List relationships for one shared CBL
 * source (#6946/#6947). The read is shared by the source detail and the
 * adoption preview through one query key, always re-checks on open because an
 * adoption changes the answer, and never mutates a list.
 */
export function useCblSourceRelationships(sourceId: number | null) {
  const enabled = sourceId !== null && Number.isInteger(sourceId) && sourceId > 0
  return useQuery({
    queryKey: queryKeys.cblSources.readingListRelationships(sourceId ?? 0),
    queryFn: () => {
      if (sourceId === null) throw new Error('Choose a shared reading list first.')
      return cblSourcesApi.readingListRelationships(sourceId)
    },
    enabled,
    staleTime: 0,
    retry: false,
  })
}
