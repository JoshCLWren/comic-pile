import { useCallback, useRef, useState } from 'react'
import type { PendingRollSequence } from '../rollLandingTypes'
import type { SelectionAnimationChoice } from './types'

export interface NonDieReveal {
  token: number
  response: PendingRollSequence['response']
  passedComic: string
}

export function useSelectionAnimationPlayback(refreshPool: (() => void) | undefined) {
  const [selectionAnimation, setSelectionAnimation] = useState<SelectionAnimationChoice | null>(null)
  const [reveal, setReveal] = useState<NonDieReveal | null>(null)
  const revealRef = useRef<NonDieReveal | null>(null)
  const timeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const clear = useCallback(() => {
    if (timeoutRef.current) { clearTimeout(timeoutRef.current); timeoutRef.current = null }
    if (revealRef.current != null) refreshPool?.()
    revealRef.current = null
    setReveal(null)
    setSelectionAnimation(null)
  }, [refreshPool])
  return { selectionAnimation, setSelectionAnimation, reveal, setReveal, revealRef, timeoutRef, clearNonDieReveal: clear }
}
