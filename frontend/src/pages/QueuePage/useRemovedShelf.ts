import { useCallback, useEffect, useRef, useState } from 'react'
import { useExcludedThreads } from '../../hooks/useQueue'

/**
 * Removed-shelf state owned outside QueuePage (#7726).
 *
 * The shelf stays unread on Queue open (#7620); the header tap enables its
 * bounded read, expands the section and scrolls to it once rows arrive.
 */
export function useRemovedShelf() {
  const [removedRequested, setRemovedRequested] = useState(false)
  const [removedExpanded, setRemovedExpanded] = useState(false)
  const removedScrollPending = useRef(false)
  const { threads: excludedThreads } = useExcludedThreads(removedRequested)

  const openRemoved = useCallback(() => {
    removedScrollPending.current = true
    setRemovedRequested(true)
    setRemovedExpanded(true)
  }, [])

  useEffect(() => {
    if (!removedScrollPending.current || excludedThreads.length === 0) return
    removedScrollPending.current = false
    document.getElementById('excluded-threads-section')?.scrollIntoView?.({ block: 'start', behavior: 'smooth' })
  }, [excludedThreads.length])

  return {
    excludedThreads,
    removedRequested,
    removedExpanded,
    setRemovedExpanded,
    openRemoved,
  }
}
