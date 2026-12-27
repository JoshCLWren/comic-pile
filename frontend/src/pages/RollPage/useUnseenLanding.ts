import { useEffect, useRef, type MutableRefObject } from 'react'
import type { RollPendingSelection, RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { RollResponse } from '../../types'

/** How long a restarted page may take to show its die before the pick just opens. */
export const UNSEEN_LANDING_WAIT_MS = 4000
const LOOK_EVERY_MS = 100

/** A pick that was drawn but never shown landing, for example because the page reloaded. */
export function isUnseenPick(selection: RollPendingSelection | null | undefined): selection is RollPendingSelection {
  return selection != null && selection.seen === false && selection.result !== null
}

function offerFromPick(pick: RollPendingSelection, sides: number): RollResponse {
  return {
    thread_id: pick.threadId, title: pick.title, issue_id: pick.issueId, issue_number: pick.issueNumber,
    result: pick.result ?? 0, die_size: pick.dieSize ?? sides, offset: 0, snoozed_count: 0,
    issues_remaining: pick.issuesRemaining, queue_position: pick.queuePosition, total_issues: pick.totalIssues,
    reading_progress: pick.readingProgress, next_issue_id: pick.nextIssueId, next_issue_number: pick.nextIssueNumber,
    explanation: pick.explanation,
  }
}

interface UnseenLandingParams {
  pendingSelection: RollPendingSelectionController | null | undefined
  /** True while this page plays its own offer. */
  busyRef: MutableRefObject<boolean>
  isRatingView: boolean
  sides: () => number
  /** Throw the die onto this offer; false while its face is not on the die. */
  land: (offer: RollResponse) => boolean
}

/**
 * Throw the die for a pick the reader never saw land (#7932). A page that
 * reloads in the middle of a roll used to open the read screen directly.
 */
export function useUnseenLanding({ pendingSelection, busyRef, isRatingView, sides, land }: UnseenLandingParams): void {
  const landRef = useRef(land)
  landRef.current = land
  const sidesRef = useRef(sides)
  sidesRef.current = sides
  const pick = pendingSelection?.selection
  const markSeen = pendingSelection?.markSeen

  useEffect(() => {
    if (!markSeen || !isUnseenPick(pick)) return
    if (isRatingView) {
      markSeen()
      return
    }
    if (busyRef.current) return
    let waited = 0
    const timer = setInterval(() => {
      waited += LOOK_EVERY_MS
      const ready = document.querySelector('#main-die-3d .dice-3d[data-art-ready="true"]') !== null
      if (busyRef.current || (ready && landRef.current(offerFromPick(pick, sidesRef.current())))) clearInterval(timer)
      else if (waited >= UNSEEN_LANDING_WAIT_MS) {
        clearInterval(timer)
        markSeen()
      }
    }, LOOK_EVERY_MS)
    return () => clearInterval(timer)
  }, [pick, markSeen, isRatingView, busyRef])
}
