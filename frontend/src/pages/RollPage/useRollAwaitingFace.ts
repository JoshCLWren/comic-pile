import { useEffect, useMemo, useState } from 'react'
import { SPIN_DURATION_MS } from '../../components/diceMotion'

/**
 * True while a roll waits for its authoritative face after the 500 ms throw
 * budget, or at once with reduced motion. The die then coasts to rest, and the
 * Roll page says that it waits instead of "Rolling…" (#7413).
 */
export function useRollAwaitingFace(isRolling: boolean, hasFace: boolean, reducedMotion: boolean): boolean {
  const waiting = isRolling && !hasFace
  // One identity per wait, so a timer from an earlier wait never marks a new one late.
  const activation = useMemo(() => (waiting ? {} : null), [waiting])
  const [lateFor, setLateFor] = useState<object | null>(null)
  useEffect(() => {
    if (!activation || reducedMotion) return
    const timer = setTimeout(() => setLateFor(activation), SPIN_DURATION_MS)
    return () => clearTimeout(timer)
  }, [activation, reducedMotion])
  return activation != null && (reducedMotion || lateFor === activation)
}
