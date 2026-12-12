import { useCallback, useEffect, useRef } from 'react'

const HISTORY_MARKER_KEY = 'queueIssueSheetMarker'

/**
 * Keep browser Back as a phone-sheet close path without leaving Queue (#6643).
 *
 * Opening pushes one same-URL history entry. Back pops it, and the popstate
 * listener closes the sheet while the gallery entry underneath stays active.
 * Closing with the sheet's own control pops the entry too, so Back afterwards
 * keeps its ordinary meaning. The marker identity distinguishes this entry from
 * an unrelated navigation that happens to share the URL.
 */
export function useQueueIssueSheetHistory() {
  const markerRef = useRef<string | null>(null)
  const closingRef = useRef<string | null>(null)
  const onBackRef = useRef<() => void>(() => {})

  useEffect(() => {
    const handlePopState = () => {
      const marker = markerRef.current
      if (marker == null) return
      if (window.history.state?.[HISTORY_MARKER_KEY] === marker) return
      markerRef.current = null
      if (closingRef.current === marker) {
        closingRef.current = null
        return
      }
      onBackRef.current()
    }
    window.addEventListener('popstate', handlePopState)
    return () => window.removeEventListener('popstate', handlePopState)
  }, [])

  const begin = useCallback((onBack: () => void) => {
    onBackRef.current = onBack
    if (markerRef.current != null) return
    const marker = `queue-issue-sheet-${Date.now()}-${Math.random().toString(36).slice(2)}`
    markerRef.current = marker
    window.history.pushState(
      { ...(window.history.state ?? {}), [HISTORY_MARKER_KEY]: marker },
      '',
    )
  }, [])

  const end = useCallback(() => {
    const marker = markerRef.current
    if (marker == null) return
    markerRef.current = null
    if (window.history.state?.[HISTORY_MARKER_KEY] === marker) {
      closingRef.current = marker
      window.history.back()
    }
  }, [])

  return { begin, end }
}
