import { useEffect, useRef, type RefObject } from 'react'

/**
 * Return focus to the stable Roll control that opens a direct read.
 *
 * The actual opener lives in an action-sheet Modal that unmounts with the
 * reading stage and leaves focus on `document.body`. The persistent candidates
 * trigger is the only stable target for that entry path, and it remounts once
 * the panel closes, so the restore runs on the open -> closed transition.
 */
export function useDirectReadReturnFocus(
  manualReadOpen: boolean,
): RefObject<HTMLButtonElement | null> {
  const triggerRef = useRef<HTMLButtonElement>(null)
  const wasOpen = useRef(false)
  useEffect(() => {
    if (manualReadOpen) {
      wasOpen.current = true
      return
    }
    if (!wasOpen.current) return
    wasOpen.current = false
    triggerRef.current?.focus()
  }, [manualReadOpen])
  return triggerRef
}
