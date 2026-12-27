import { useEffect, useMemo, useState } from 'react'
import { PENDING_AFTER_MS } from '../../components/diceThrow'
import type { DiceLaunchContext } from '../../components/diceTypes'

/** True once a roll has waited so long for its face that the die calms down (#7522). */
export function useRollAwaitingFace(waiting: boolean, launch: DiceLaunchContext | null): boolean {
  // One identity per throw, so an earlier wait or a retry never marks a new one late.
  const activation = useMemo(() => (waiting ? { launch } : null), [waiting, launch])
  const [lateFor, setLateFor] = useState<object | null>(null)
  useEffect(() => {
    if (!activation) return
    const timer = setTimeout(() => setLateFor(activation), PENDING_AFTER_MS)
    return () => clearTimeout(timer)
  }, [activation])
  return activation != null && lateFor === activation
}
