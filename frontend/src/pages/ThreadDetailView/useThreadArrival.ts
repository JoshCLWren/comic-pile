import { useEffect, useRef, type Dispatch, type MutableRefObject, type SetStateAction } from 'react'
import type { useThreadBlockingInfo } from '../../hooks/useDependencies'
import type { useIssueCards } from '../../hooks/useIssueCards'
import type { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import type { useThread } from '../../hooks/useThread'
import type { useThreadIssuePages } from '../../hooks/useThreadIssues'
import { requestSemanticScroll } from '../../scroll/scrollCoordinator'

// Part of ThreadDetailView, split out for #7427. The page calls these three
// hooks in this order, at the place the effects had in the page.

type Setter<T> = Dispatch<SetStateAction<T>>

interface ArrivalResetInput {
  threadId: number | null
  requestedIssueId: number
  locationKey: string
  hasIssueParam: boolean
  focusedIssueRef: MutableRefObject<number | null>
  setIssuesExpanded: Setter<boolean>
  setDeepLinkedIssueId: Setter<number | null>
  setDeepLinkNotice: Setter<string | null>
  setBulkSelectMode: Setter<boolean>
  setSelectedIssueIds: Setter<Set<number>>
  setBulkNotice: Setter<string | null>
  setTagEditorIssue: Setter<{ id: number; issue_number: string } | null>
}

/** Resets the arrival state when the thread, the issue target, or the history entry changes. */
export function useArrivalReset({
  threadId, requestedIssueId, locationKey, hasIssueParam, focusedIssueRef, setIssuesExpanded,
  setDeepLinkedIssueId, setDeepLinkNotice, setBulkSelectMode, setSelectedIssueIds, setBulkNotice,
  setTagEditorIssue,
}: ArrivalResetInput) {
  const activeThreadIdRef = useRef<number | null>(null)
  const lastLocationKeyRef = useRef<string>(locationKey)
  useEffect(() => {
    if (activeThreadIdRef.current !== threadId) {
      activeThreadIdRef.current = threadId
      setIssuesExpanded(requestedIssueId > 0)
      focusedIssueRef.current = null
      lastLocationKeyRef.current = locationKey
      setDeepLinkedIssueId(null)
      setDeepLinkNotice(null)
      setBulkSelectMode(false)
      setSelectedIssueIds(new Set())
      setBulkNotice(null)
      setTagEditorIssue(null)
    } else if (locationKey !== lastLocationKeyRef.current) {
      // Back/Forward or other in-thread navigation: reset arrival state so the
      // new (or restored) target is re-applied deterministically.
      lastLocationKeyRef.current = locationKey
      if (requestedIssueId > 0) {
        setIssuesExpanded(true)
      }
      focusedIssueRef.current = null
      setDeepLinkedIssueId(null)
      setDeepLinkNotice(null)
    } else if (requestedIssueId > 0 && focusedIssueRef.current !== requestedIssueId) {
      // Same thread, new issue target (e.g. a pasted link):
      // expand the list and clear any previous arrival state so the new target
      // is scrolled to, focused, and highlighted.
      setIssuesExpanded(true)
      focusedIssueRef.current = null
      setDeepLinkedIssueId(null)
      setDeepLinkNotice(null)
    } else if (requestedIssueId === 0) {
      // Plain thread navigation: clear arrival tracking without collapsing an
      // already-expanded list.
      focusedIssueRef.current = null
      setDeepLinkedIssueId(null)
      if (hasIssueParam) {
        setDeepLinkNotice("That issue isn't in this series.")
      } else {
        setDeepLinkNotice(null)
      }
    }
  }, [
    threadId,
    requestedIssueId,
    locationKey,
    hasIssueParam,
    focusedIssueRef,
    setIssuesExpanded,
    setDeepLinkedIssueId,
    setDeepLinkNotice,
    setBulkSelectMode,
    setSelectedIssueIds,
    setBulkNotice,
    setTagEditorIssue,
  ])
}

interface ViewFocusRefreshInput {
  threadId: number | null
  canonicalBoundaryUnavailable: boolean
  nextBoundaryIssueId: number | null
  issuesExpanded: boolean
  issuesError: boolean
  refetch: ReturnType<typeof useThread>['refetch']
  refetchBoundaries: ReturnType<typeof useReadingBoundaries>['refetch']
  refetchLegacyBlockingInfo: ReturnType<typeof useThreadBlockingInfo>['refetch']
  refetchIssueCards: ReturnType<typeof useIssueCards>['refetch']
}

  // A rename in another tab must be reconciled as soon as this view regains
  // focus. TanStack Query v5's focus manager only listens for
  // `visibilitychange`, so regaining a still-visible window (a `focus` with no
  // visibility change) would otherwise wait out the 30s staleTime. Listen for
  // both events and refresh only the sources this view renders; when the
  // visibilitychange path already started a fetch, TanStack joins it instead
  // of issuing a duplicate request.
export function useViewFocusRefresh({
  threadId, canonicalBoundaryUnavailable, nextBoundaryIssueId, issuesExpanded, issuesError, refetch,
  refetchBoundaries, refetchLegacyBlockingInfo, refetchIssueCards,
}: ViewFocusRefreshInput) {
  useEffect(() => {
    function onViewFocus() {
      if (document.visibilityState !== 'visible') return
      // `refetch()` still runs a disabled query's queryFn, so refresh only the
      // sources this view actually renders. Otherwise the canonical deployment
      // would POST a null thread id to the legacy blocking batch on every focus.
      if (threadId != null) {
        void refetch()
        void refetchBoundaries()
      }
      if (canonicalBoundaryUnavailable) void refetchLegacyBlockingInfo()
      if (nextBoundaryIssueId != null || (issuesExpanded && !issuesError)) void refetchIssueCards()
    }
    document.addEventListener('visibilitychange', onViewFocus)
    window.addEventListener('focus', onViewFocus)
    return () => {
      document.removeEventListener('visibilitychange', onViewFocus)
      window.removeEventListener('focus', onViewFocus)
    }
  }, [
    threadId,
    canonicalBoundaryUnavailable,
    nextBoundaryIssueId,
    issuesExpanded,
    issuesError,
    refetch,
    refetchBoundaries,
    refetchLegacyBlockingInfo,
    refetchIssueCards,
  ])
}

interface DeepLinkArrivalInput {
  threadTagEditorRequested: boolean
  issuesExpanded: boolean
  requestedIssueId: number
  hasIssueParam: boolean
  locationKey: string
  issuesQuery: ReturnType<typeof useThreadIssuePages>
  focusedIssueRef: MutableRefObject<number | null>
  setDeepLinkedIssueId: Setter<number | null>
  setDeepLinkNotice: Setter<string | null>
}

// Deep-link arrival (#3626): jump straight to the exact canonical issue named
// by `?issue=<issue_id>`, focus it so keyboard and assistive-technology users
// start at the issue the link named, and mark it as the arrival target so it
// is visually identifiable. Issue ids are canonical, so identically numbered
// comics in other series cannot be targeted by mistake.
export function useDeepLinkArrival({
  threadTagEditorRequested, issuesExpanded, requestedIssueId, hasIssueParam, locationKey, issuesQuery,
  focusedIssueRef, setDeepLinkedIssueId, setDeepLinkNotice,
}: DeepLinkArrivalInput) {
  useEffect(() => {
    // The thread tag editor can be opened by an inherited-source link while a
    // deep link names an issue row. The editor owns focus then; scrolling and
    // focusing the row behind the modal would steal focus out of the dialog
    // (issue #4332). Closing the editor restores the normal arrival behavior.
    if (threadTagEditorRequested) return
    if (!issuesExpanded || requestedIssueId <= 0) {
      setDeepLinkedIssueId(null)
      focusedIssueRef.current = null
      if (hasIssueParam && requestedIssueId === 0) {
        setDeepLinkNotice("That issue isn't in this series.")
      }
      return
    }
    if (focusedIssueRef.current === requestedIssueId) return
    const row = document.getElementById(`issue-${requestedIssueId}`)
    if (!row) {
      if (issuesQuery.hasNextPage && !issuesQuery.isFetching && !issuesQuery.isFetchNextPageError) {
        void issuesQuery.fetchNextPage()
      } else if (!issuesQuery.hasNextPage || issuesQuery.isFetchNextPageError) {
        // Pagination exhausted or failed without finding the target; clear any
        // stale highlight from a previous navigation.
        setDeepLinkedIssueId(null)
        setDeepLinkNotice("That issue isn't in this series.")
      }
      return
    }
    // `instant` skips smooth scrolling so a long issue list lands on the target
    // immediately; `preventScroll` stops the focus call from scrolling again.
    // The scroll waits for the route restore to end: a restore that is still
    // settling puts the page back at the top.
    requestSemanticScroll(() => row.scrollIntoView?.({ block: 'center', behavior: 'instant' }))
    row.focus({ preventScroll: true })
    focusedIssueRef.current = requestedIssueId
    setDeepLinkedIssueId(requestedIssueId)
    setDeepLinkNotice(null)
  }, [
    issuesExpanded,
    requestedIssueId,
    issuesQuery,
    hasIssueParam,
    locationKey,
    threadTagEditorRequested,
    focusedIssueRef,
    setDeepLinkedIssueId,
    setDeepLinkNotice,
  ])
}
