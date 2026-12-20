import { useEffect, useRef, useState } from 'react'
import { readOwnedCblList, type OwnedCblListLink } from '../../utils/cblAdoptionOwnership'
import type { ReadingGraphChoices } from '../../utils/readingGraphOverlaps'

/** Saved checklist choices for one source, keyed by its content hash. */
export interface SourceDecision {
  content_hash: string
  series: Record<string, boolean>
  entries: Record<string, boolean>
}

/**
 * All local state of the CBL browser. The hooks of this page share it, so
 * every piece of state keeps one owner.
 *
 * @param submittedQuery - The search in the URL, which seeds the search field.
 * @param deepLinkedListId - The source the URL opens, which resets the view when it changes.
 */
export function useCblBrowserState(submittedQuery: string, deepLinkedListId: number | null) {
  const [queryDraft, setQueryDraft] = useState(submittedQuery)
  const [customizing, setCustomizing] = useState(false)
  const [confirmOpen, setConfirmOpen] = useState(false)
  const [seriesDecisions, setSeriesDecisions] = useState<Record<string, boolean>>({})
  const [entryDecisions, setEntryDecisions] = useState<Record<string, boolean>>({})
  const [expandedGroups, setExpandedGroups] = useState<Record<string, boolean>>({})
  /**
   * Reader choices keyed by source list id, so returning to a previously
   * reviewed source restores its selections and unresolved warnings instead
   * of silently resetting them (#4014).
   */
  const [sourceDecisions, setSourceDecisions] = useState<Record<number, SourceDecision>>({})
  // Ref to access current sourceDecisions in useEffect without adding it to deps.
  // sourceDecisions is deliberately omitted from the stale-detection effect's
  // dependency array: that effect clears sourceDecisions on a content-hash
  // mismatch, so including it would re-trigger the effect after every clear and
  // restart a render loop. The ref reads the latest saved decisions without
  // scheduling a re-render (see the stale-detection effect in useCblChoiceMemory).
  const sourceDecisionsRef = useRef(sourceDecisions)
  sourceDecisionsRef.current = sourceDecisions
  const [staleReview, setStaleReview] = useState(false)
  /** The commit response omitted a canonical list ID; never fall back to a plan. */
  const [commitMissingListId, setCommitMissingListId] = useState(false)
  /**
   * Committed source-linked Reading List pointer for the source on screen.
   * Loaded from committed state on source change and refreshed after a commit;
   * it is never inferred from a display name or a legacy plan.
   */
  const [ownedLink, setOwnedLink] = useState<OwnedCblListLink | null>(null)
  /** Prevent the committed-choice restore effect from rewriting later local edits. */
  const restoredLinkRef = useRef<string | null>(null)
  /**
   * Series-level answers for the prospective graph. Keyed by the server's
   * stable overlap identity; restored from saved decisions on reopen.
   */
  const [overlapChoices, setOverlapChoices] = useState<ReadingGraphChoices>({})
  const [graphDialogOpen, setGraphDialogOpen] = useState(false)
  /** Whether finishing the questionnaire should continue into the add confirmation. */
  const [graphDialogContinuesAdd, setGraphDialogContinuesAdd] = useState(false)
  /**
   * Source id of the current or most recent commit attempt. Commit callbacks
   * compare it with the viewed source so a settled Add never rewrites another
   * source's view, and a stale settled result gets discarded.
   */
  const [commitSourceId, setCommitSourceId] = useState<number | null>(null)
  /** The deep-linked source currently on screen, read by late-settling commit callbacks. */
  const viewedSourceIdRef = useRef<number | null>(null)
  const commitMutationRef = useRef<{ isPending: boolean; reset: () => void } | null>(null)

  // Keep the visible search field aligned with the URL, including browser Back.
  useEffect(() => {
    setQueryDraft(submittedQuery)
  }, [submittedQuery])

  // Late-settling commit callbacks read this mirror instead of a stale closure
  // so they can tell whether the reader still looks at the source they added.
  // Assign during render rather than in an effect: a request can settle between
  // a Back/Forward render and its effects, and the callbacks must already see
  // the new view then.
  viewedSourceIdRef.current = deepLinkedListId

  useEffect(() => {
    setCustomizing(false)
    setConfirmOpen(false)
    setSeriesDecisions({})
    setEntryDecisions({})
    setExpandedGroups({})
    setStaleReview(false)
    setCommitMissingListId(false)
    setOverlapChoices({})
    setGraphDialogOpen(false)
    setGraphDialogContinuesAdd(false)
    setOwnedLink(deepLinkedListId === null ? null : readOwnedCblList(deepLinkedListId))
    restoredLinkRef.current = null
    // Restore the checklist saved for the source the URL now shows (#4014),
    // after the reset above, so Back/Forward and the results list both return
    // the reader to the choices they already made.
    if (deepLinkedListId !== null) {
      const saved = sourceDecisionsRef.current[deepLinkedListId]
      if (saved) {
        setSeriesDecisions(saved.series)
        setEntryDecisions(saved.entries)
      }
    }
    // A commit still running belongs to the reader, not to whichever source
    // Back/Forward just re-opened: keep it tracked so the pending Add stays
    // blocked, and only discard a settled result (its callbacks check the
    // view before they navigate or surface errors).
    const mutation = commitMutationRef.current
    if (mutation && !mutation.isPending) mutation.reset()
  }, [deepLinkedListId])

  return {
    queryDraft,
    setQueryDraft,
    customizing,
    setCustomizing,
    confirmOpen,
    setConfirmOpen,
    seriesDecisions,
    setSeriesDecisions,
    entryDecisions,
    setEntryDecisions,
    expandedGroups,
    setExpandedGroups,
    sourceDecisions,
    setSourceDecisions,
    sourceDecisionsRef,
    staleReview,
    setStaleReview,
    commitMissingListId,
    setCommitMissingListId,
    ownedLink,
    setOwnedLink,
    restoredLinkRef,
    overlapChoices,
    setOverlapChoices,
    graphDialogOpen,
    setGraphDialogOpen,
    graphDialogContinuesAdd,
    setGraphDialogContinuesAdd,
    commitSourceId,
    setCommitSourceId,
    viewedSourceIdRef,
    commitMutationRef,
  }
}
