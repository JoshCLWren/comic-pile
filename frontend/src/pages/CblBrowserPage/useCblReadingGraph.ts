import { useEffect, useLayoutEffect, useMemo, useRef, type Dispatch, type SetStateAction } from 'react'
import { useQuery } from '@tanstack/react-query'
import { queryKeys } from '../../query/queryKeys'
import type { CBLAdoptionPreview } from '../../services/api-cbl-sources'
import { readingGraphApi, type ReadingGraphPreview } from '../../services/api-reading-graph'
import {
  buildReadingGraphRequest,
  readingGraphSeriesLabel,
  unresolvedOverlaps,
  withLocalChoices,
  type ReadingGraphChoices,
} from '../../utils/readingGraphOverlaps'

/**
 * Load the prospective reading graph for the opened source and keep the
 * reader's overlap answers aligned with it.
 *
 * @param selectedSourceId - The opened source, or null in the catalog view.
 * @param preview - The local projection of the reader's checklist.
 * @param overlapChoices - The reader's series-level overlap answers.
 * @param setOverlapChoices - Setter for those answers.
 * @returns The graph query, the graph with local answers, and derived state.
 */
export function useCblReadingGraph(
  selectedSourceId: number | null,
  preview: CBLAdoptionPreview | null,
  overlapChoices: ReadingGraphChoices,
  setOverlapChoices: Dispatch<SetStateAction<ReadingGraphChoices>>,
) {
  const graphPreviewRef = useRef<ReadingGraphPreview | null>(null)
  /**
   * The graph preview follows the reader's checklist and answers. `preview` is
   * already a local projection of the checklist, so unchecking a whole volume
   * removes its conflicts from the next graph request. Only resolved positions
   * are sent: missing comics do not exist in the graph yet, and the preview API
   * rejects unresolved source positions (#4014).
   */
  const includedPositions = useMemo(
    () =>
      preview
        ? preview.entries
            .filter((entry) => entry.adopted && entry.resolved_issue_id !== null)
            .map((entry) => entry.cbl_position)
        : [],
    [preview],
  )
  const graphQuery = useQuery({
    queryKey: queryKeys.readingGraph.preview(
      selectedSourceId ?? 0,
      includedPositions,
      overlapChoices,
    ),
    queryFn: () => {
      if (selectedSourceId === null) throw new Error('Choose a shared reading list first.')
      return readingGraphApi.preview(
        selectedSourceId,
        buildReadingGraphRequest(includedPositions, graphPreviewRef.current, overlapChoices),
      )
    },
    enabled: selectedSourceId !== null && preview !== null,
    placeholderData: (previous) => previous,
    retry: false,
  })
  const graphServerPreview = graphQuery.data ?? null
  // Keep the latest server preview for the next request's overlap payload.
  // A layout effect runs before React Query's fetch effect, so a new checklist
  // answer never sends an older preview while still avoiding a render-phase
  // side effect.
  useLayoutEffect(() => {
    if (graphQuery.data) graphPreviewRef.current = graphQuery.data
  }, [graphQuery.data])

  /**
   * Keep local answers aligned with the server graph: honour decisions the
   * server has already saved for this reader/list, and drop answers whose
   * conflict no longer exists after a checklist change.
   */
  useEffect(() => {
    const data = graphQuery.data
    if (!data) return
    setOverlapChoices((current) => {
      const existing = new Set(data.overlaps.map((overlap) => overlap.overlap_id))
      const next: ReadingGraphChoices = {}
      let changed = false
      for (const [overlapId, choice] of Object.entries(current)) {
        if (existing.has(overlapId)) next[overlapId] = choice
        else changed = true
      }
      for (const overlap of data.overlaps) {
        if (!(overlap.overlap_id in next) && overlap.selected_choice !== null) {
          next[overlap.overlap_id] = overlap.selected_choice
          changed = true
        }
      }
      return changed ? next : current
    })
  }, [graphQuery.data, setOverlapChoices])

  const graph = useMemo(
    () => (graphServerPreview ? withLocalChoices(graphServerPreview, overlapChoices) : null),
    [graphServerPreview, overlapChoices],
  )
  const pendingOverlaps = unresolvedOverlaps(graph, overlapChoices)
  const graphLoading =
    selectedSourceId !== null && preview !== null && (graphQuery.isPending || graphQuery.isFetching) && !graphQuery.isError
  const graphUnavailable = selectedSourceId !== null && preview !== null && graphQuery.isError
  const graphCycleErrors = graph?.cycle_errors ?? []
  const pendingOverlapNames = pendingOverlaps
    .map((overlap) => readingGraphSeriesLabel(overlap.waiting_series))
    .join(', ')

  return {
    graphQuery,
    graph,
    pendingOverlaps,
    pendingOverlapNames,
    graphLoading,
    graphUnavailable,
    graphCycleErrors,
  }
}
