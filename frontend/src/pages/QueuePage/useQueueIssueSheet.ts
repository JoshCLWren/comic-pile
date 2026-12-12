import { useCallback, useEffect, useRef, useState } from 'react'
import { readAppScrollOffset } from '../../scroll/appScrollElement'
import {
  requestSemanticScroll,
  restoreRouteScrollPosition,
  waitForLayoutSettled,
} from '../../scroll/scrollCoordinator'
import { useQueueIssueSheetHistory } from './useQueueIssueSheetHistory'

/** Snapshot handed to the page-owned exact-issue sheet at open time. */
export interface QueueIssueSheetRequest {
  threadId: number
  threadTitle: string
  issuesRemaining?: number | null
  onMigrate?: () => void
}

interface OriginCapture {
  anchorId: string
  anchorTop: number
  /** Surviving-row candidates in visual order, nearest first on each side. */
  followingAnchorIds: string[]
  precedingAnchorIds: string[]
}

interface OpenSheet extends QueueIssueSheetRequest {
  origin: HTMLElement | null
  capture: OriginCapture | null
}

const ANCHOR_SELECTOR = '[data-scroll-anchor]'
const OPENER_CONTROL_SELECTOR = 'button[aria-label="Read & Rate"]'

function anchorSelector(anchorId: string): string {
  return `[data-scroll-anchor="${anchorId.replaceAll('"', '\\"')}"]`
}

function anchorIdOf(element: Element): string {
  return element.getAttribute('data-scroll-anchor') ?? ''
}

function anchorIdsOf(elements: Element[]): string[] {
  const anchorIds: string[] = []
  for (const element of elements) {
    const anchorId = anchorIdOf(element)
    if (anchorId !== '') anchorIds.push(anchorId)
  }
  return anchorIds
}

/**
 * Remember where the opening row sat among its rendered neighbours.
 *
 * The capture happens at open time because a successful cover repair can
 * remove the row from the active filter while the sheet is still open
 * (#6666); by close time the origin element is gone and only the captured
 * order can name the nearest surviving neighbour.
 */
function captureOrigin(threadId: number): OriginCapture | null {
  if (typeof document === 'undefined') return null
  const anchorId = `thread-${threadId}`
  const anchors = Array.from(document.querySelectorAll(ANCHOR_SELECTOR))
  const index = anchors.findIndex((element) => anchorIdOf(element) === anchorId)
  if (index < 0) return null
  return {
    anchorId,
    anchorTop: anchors[index].getBoundingClientRect().top,
    followingAnchorIds: anchorIdsOf(anchors.slice(index + 1)),
    precedingAnchorIds: anchorIdsOf(anchors.slice(0, index)).reverse(),
  }
}

/** The same row control that opens a sheet, re-queried inside a surviving row. */
function openerControlIn(anchor: Element): HTMLElement | null {
  const control = anchor.querySelector<HTMLElement>(OPENER_CONTROL_SELECTOR)
  if (control != null) return control
  return anchor instanceof HTMLElement ? anchor : null
}

function findSurvivingAnchor(capture: OriginCapture): Element | null {
  for (const anchorId of [...capture.followingAnchorIds, ...capture.precedingAnchorIds]) {
    const anchor = document.querySelector(anchorSelector(anchorId))
    if (anchor != null) return anchor
  }
  return null
}

/**
 * Page-owned phone Queue sheet (#6643, neighbour restore #6666).
 *
 * The sheet state lives here rather than in `QueueThreadCard` so it survives
 * its own row leaving the filtered list: a successful cover repair under the
 * Missing covers filter removes the opened row on the next Queue read, and
 * the reader must still be able to close the drawer. At close, the origin
 * row is restored exactly as before when it survives; when it is gone, the
 * nearest surviving neighbour (the following row, else the preceding one)
 * receives focus and is placed at the origin row's captured visual offset —
 * the same anchor arithmetic `useScrollRestoration` uses for route returns.
 * The active browse filter is never touched.
 */
export function useQueueIssueSheet() {
  const [sheet, setSheet] = useState<OpenSheet | null>(null)
  const sheetRef = useRef<OpenSheet | null>(null)
  const returnFocusRef = useRef<HTMLElement | null>(null)
  // Bumped on every open/close/unmount so a stale settle watch can never
  // scroll after the reader has moved on to another sheet.
  const scrollSessionRef = useRef(0)
  const closeRef = useRef<() => void>(() => {})
  const { begin, end } = useQueueIssueSheetHistory()

  const cancelPendingScroll = useCallback(() => {
    scrollSessionRef.current += 1
  }, [])

  useEffect(() => cancelPendingScroll, [cancelPendingScroll])

  // Place the surviving neighbour where the removed origin row sat. Deferred
  // to the next frame so the sheet's own scroll-lock release (which restores
  // the raw saved offset) settles first; the anchor delta then corrects the
  // one-row shift the removal caused. Re-applied through the shared layout
  // settle contract so virtualizer re-measurement after the removal cannot
  // leave the neighbour one row off.
  const scheduleNeighborScroll = useCallback(
    (anchorId: string, anchorTop: number) => {
      const session = ++scrollSessionRef.current
      const resolveTarget = (): number | null => {
        const anchor = document.querySelector(anchorSelector(anchorId))
        if (anchor == null) return null
        return Math.max(
          0,
          readAppScrollOffset() + anchor.getBoundingClientRect().top - anchorTop,
        )
      }
      const apply = () => {
        const target = resolveTarget()
        if (target == null) return
        requestSemanticScroll(() => restoreRouteScrollPosition(target))
      }
      if (typeof window !== 'undefined' && 'requestAnimationFrame' in window) {
        window.requestAnimationFrame(() => {
          if (session !== scrollSessionRef.current) return
          apply()
          void waitForLayoutSettled({
            isCancelled: () => session !== scrollSessionRef.current,
            needsReapply: () => {
              const target = resolveTarget()
              return target != null && Math.abs(target - readAppScrollOffset()) > 1
            },
            reapply: apply,
          })
        })
      } else {
        apply()
      }
    },
    [],
  )

  const closeIssueSheet = useCallback(() => {
    const current = sheetRef.current
    if (current == null) return
    sheetRef.current = null

    const capture = current.capture
    if (capture != null) {
      const originAnchor = document.querySelector(anchorSelector(capture.anchorId))
      if (originAnchor != null) {
        // The origin row survives (or was remounted by the virtualizer):
        // restore its current opener control; Modal's raw scroll restore is
        // correct because the row itself never left the list.
        if (current.origin?.isConnected !== true) {
          returnFocusRef.current = openerControlIn(originAnchor)
        }
      } else {
        const neighborAnchor = findSurvivingAnchor(capture)
        if (neighborAnchor != null) {
          returnFocusRef.current = openerControlIn(neighborAnchor)
          scheduleNeighborScroll(anchorIdOf(neighborAnchor), capture.anchorTop)
        }
      }
    }

    setSheet(null)
    end()
  }, [end, scheduleNeighborScroll])

  useEffect(() => {
    closeRef.current = closeIssueSheet
  })

  const openIssueSheet = useCallback(
    (request: QueueIssueSheetRequest, origin: HTMLElement | null) => {
      cancelPendingScroll()
      returnFocusRef.current = origin
      const open: OpenSheet = {
        ...request,
        origin,
        capture: captureOrigin(request.threadId),
      }
      sheetRef.current = open
      // Browser Back closes through the same path; the history hook clears
      // its marker before invoking this, so `end()` inside close is a no-op.
      begin(() => closeRef.current())
      setSheet(open)
    },
    [begin, cancelPendingScroll],
  )

  const exposedSheet: QueueIssueSheetRequest | null = sheet

  return { sheet: exposedSheet, openIssueSheet, closeIssueSheet, returnFocusRef }
}
