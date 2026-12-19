import { useEffect, useRef, useState } from 'react'
import { createDiceLaunchContext } from '../components/diceThrowMotion'
import type { DiceLaunchContext, DiceSpinCommand } from '../components/diceTypes'

/**
 * Fixture "server" latency for the authoritative throw preview (#7364): the
 * offer answer lands inside the 500 ms throw envelope, like a prompt Roll
 * response, so the landing keeps the remaining launch budget.
 */
const THROW_RESPONSE_DELAY_MS = 120

export interface AuthoritativeThrow {
  spin: DiceSpinCommand | null
  launch: DiceLaunchContext | null
  settled: { token: number; face: number } | null
  /** Starts one seeded throw toward `targetFace` and commands it after the fixture delay. */
  start: (targetFace: number) => void
  /** Records the renderer's settle report for one commanded token. */
  settle: (token: number, face: number) => void
}

/**
 * Authoritative throw preview state (#7364). Mirrors the Roll page handoff:
 * one activation starts the seeded throw, the fixture offer commands the
 * exact face with its own token, and the renderer reports the settle back.
 */
export function useAuthoritativeThrow(): AuthoritativeThrow {
  const [spin, setSpin] = useState<DiceSpinCommand | null>(null)
  const [launch, setLaunch] = useState<DiceLaunchContext | null>(null)
  const [settled, setSettled] = useState<{ token: number; face: number } | null>(null)
  const tokenRef = useRef(0)
  const timerRef = useRef<number | null>(null)

  useEffect(() => () => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current)
  }, [])

  function start(targetFace: number) {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current)
    const token = ++tokenRef.current
    const drawLaunch = createDiceLaunchContext(0, 0)
    setLaunch(drawLaunch)
    setSpin(null)
    setSettled(null)
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null
      setSpin({ token, face: targetFace, launch: drawLaunch })
    }, THROW_RESPONSE_DELAY_MS)
  }

  function settle(token: number, face: number) {
    setSettled({ token, face })
  }

  return { spin, launch, settled, start, settle }
}

export function ThrowButton({ targetFace, onStart }: { targetFace: number; onStart: () => void }) {
  return (
    <button
      type="button"
      data-testid="throw-die"
      onClick={onStart}
      title="Runs the authoritative Roll throw: seeded tumble, fixture offer, exact settle (#7364)."
      className="rounded-lg border border-[var(--theme-comic-accent)]/60 px-3 py-2 text-xs font-black uppercase tracking-widest text-[var(--theme-comic-accent)] hover:bg-[var(--theme-comic-accent)]/20"
    >
      Throw to face {targetFace}
    </button>
  )
}

export function ThrowResult({ settled }: { settled: { token: number; face: number } | null }) {
  return (
    <p
      data-testid="throw-result"
      data-token={settled ? String(settled.token) : ''}
      data-face={settled ? String(settled.face) : ''}
      className="text-center text-xs font-semibold text-[var(--theme-text-primary)]"
    >
      {settled
        ? `Settled on face ${settled.face} (token ${settled.token})`
        : 'No authoritative throw yet'}
    </p>
  )
}
