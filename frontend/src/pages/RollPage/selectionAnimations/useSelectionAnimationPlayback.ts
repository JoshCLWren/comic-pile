import { useCallback, useRef, useState } from 'react'
import type { PendingRollSequence } from '../rollLandingTypes'
import type { SelectionAnimationChoice } from './types'

export interface NonDieReveal {
  token: number
  response: PendingRollSequence['response']
  passedComic: string
}

export interface SelectionAnimationWinner {
  threadId: number
  issueId: number | null
  title: string
  issueNumber: string | null
}

export function useSelectionAnimationPlayback(refreshPool: (() => void) | undefined) {
  const [selectionAnimation, setSelectionAnimation] = useState<SelectionAnimationChoice | null>(null)
  const [selectionAnimationWinner, setSelectionAnimationWinner] = useState<SelectionAnimationWinner | null>(null)
  const revealRef = useRef<NonDieReveal | null>(null)
  const timeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const clear = useCallback(() => {
    if (timeoutRef.current) { clearTimeout(timeoutRef.current); timeoutRef.current = null }
    if (revealRef.current != null) refreshPool?.()
    revealRef.current = null
    setSelectionAnimationWinner(null)
    setSelectionAnimation(null)
  }, [refreshPool])
  return { selectionAnimation, setSelectionAnimation, selectionAnimationWinner, setSelectionAnimationWinner, revealRef, timeoutRef, clearNonDieReveal: clear }
}
