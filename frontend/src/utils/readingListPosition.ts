import { useQuery } from '@tanstack/react-query'
import { customCBLApi, type ReadingListReader } from '../services/api-custom-cbl'
import { queryKeys } from '../query/queryKeys'

type SavedEntry = ReadingListReader['entries'][number]

export function useSavedReadingList(listId: number | null) {
  return useQuery({
    queryKey: queryKeys.customCBLs.reader(listId ?? 0),
    queryFn: () => customCBLApi.getReader(listId ?? 0),
    enabled: listId !== null,
  })
}

/** Present a server decision, never reconstruct it from authored order. */
export function positionWaitText(entry: SavedEntry | undefined): string | null {
  if (!entry || entry.skipped || entry.status === 'read') return null
  if (entry.availability === 'later') return 'After earlier unread issues in this series.'
  if (entry.availability === 'excluded') return 'Excluded from your collection.'
  if (entry.availability === 'inactive') return 'Series is inactive.'
  if (entry.availability !== 'blocked') return null
  const reasons = [...new Set([
    ...(entry.explanation?.blocking_dependencies ?? []).map(({ label }) => label),
    ...(entry.explanation?.blocking_reasons ?? []),
  ])]
  if (reasons.length === 0) return 'Waiting; details unavailable.'
  return reasons.length > 2
    ? `Waiting: ${reasons[0]} (+${reasons.length - 1} more).`
    : `Waiting: ${reasons.join('; ')}.`
}
