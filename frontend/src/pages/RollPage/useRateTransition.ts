import { useCallback, useEffect, useRef, useState } from 'react'
import type { DiceFaceArt } from '../../components/diceTypes'
import type { CoverFlightState } from './components/CoverFlight'
import {
  COVER_CROSSFADE_MS,
  coverUrlForSettledFace,
  faceForSettledIdentity,
  readDieRect,
  readRateRect,
  type SettledFaceIdentity,
  type TransitionPoolEntry,
  type TransitionRect,
} from './rateTransition'

/** Presentation-only pause after a real settle, never a substitute for it. */
export const SETTLED_PRESENTATION_MS = 180

export type RateTransitionStage = 'idle' | 'settled' | 'expanding' | 'rating' | 'reversing'

interface UseRateTransitionParams {
  reducedMotion: boolean
  isRatingView: boolean
  pool: readonly TransitionPoolEntry[]
  faceArt: readonly DiceFaceArt[]
  /** Called only after the renderer has reported the exact settled face. */
  onSettledEnter: (token: number, face: number) => void
}

interface PendingSettle {
  token: number
  face: number
}

interface ExitIntent {
  identity: SettledFaceIdentity
  rect: TransitionRect
  url: string
}

/**
 * Presentation-only bridge between the renderer's authoritative settle signal
 * and the canonical Rate workspace (#6031, #6638). It never selects an issue,
 * issues a command, or delays a mutation: `onSettledEnter` is invoked only after
 * the renderer reports the exact face, and exit animations run after the domain
 * mutation has committed and Rate has closed.
 *
 * The same-issue medium cover is captured at settle and kept as the Rate
 * background while the full-size original decodes. The original upgrades it
 * with an opacity-only crossfade; a failed original leaves the warm art in
 * place instead of a blank surface or a spinner over good artwork.
 */
export function useRateTransition({
  reducedMotion,
  isRatingView,
  pool,
  faceArt,
  onSettledEnter,
}: UseRateTransitionParams) {
  const [stage, setStage] = useState<RateTransitionStage>('idle')
  const [flight, setFlight] = useState<CoverFlightState | null>(null)
  const [warmCover, setWarmCover] = useState<string | null>(null)
  const [originalReady, setOriginalReady] = useState(false)
  const [reverseFlight, setReverseFlight] = useState<CoverFlightState | null>(null)
  const [reverseTargetFace, setReverseTargetFace] = useState<number | null>(null)

  const paramsRef = useRef({ reducedMotion, pool, faceArt, onSettledEnter })
  paramsRef.current = { reducedMotion, pool, faceArt, onSettledEnter }
  const pendingRef = useRef<PendingSettle | null>(null)
  const exitRef = useRef<ExitIntent | null>(null)
  const forwardUrlRef = useRef<string | null>(null)
  const forwardRectRef = useRef<TransitionRect | null>(null)
  const warmUrlRef = useRef<string | null>(null)
  const originalReadyRef = useRef(false)
  const wasRatingRef = useRef(isRatingView)
  const timersRef = useRef<number[]>([])
  const framesRef = useRef<number[]>([])

  const clearScheduled = useCallback(() => {
    for (const timer of timersRef.current) window.clearTimeout(timer)
    for (const frame of framesRef.current) window.cancelAnimationFrame(frame)
    timersRef.current = []
    framesRef.current = []
  }, [])

  const reset = useCallback(() => {
    clearScheduled()
    pendingRef.current = null
    exitRef.current = null
    forwardUrlRef.current = null
    warmUrlRef.current = null
    originalReadyRef.current = false
    setStage('idle')
    setFlight(null)
    setWarmCover(null)
    setOriginalReady(false)
    setReverseFlight(null)
    setReverseTargetFace(null)
  }, [clearScheduled])

  /** Start the brief upright-face presentation after a genuine renderer settle. */
  const beginSettledPresentation = useCallback((
    token: number,
    face: number,
    _identity: SettledFaceIdentity,
  ) => {
    if (pendingRef.current?.token === token) return
    pendingRef.current = { token, face }
    clearScheduled()

    const { reducedMotion: skipMotion, faceArt: art, onSettledEnter: enter } = paramsRef.current
    const url = coverUrlForSettledFace(art, face)
    const rect = skipMotion ? null : readDieRect(face)
    warmUrlRef.current = url
    originalReadyRef.current = false
    setWarmCover(url)
    setOriginalReady(false)
    if (!rect || !url) {
      // Missing art, hidden die or reduced motion still reaches the exact Rate
      // result; only the decorative expansion is skipped.
      enter(token, face)
      setStage('rating')
      return
    }

    forwardUrlRef.current = url
    forwardRectRef.current = rect
    setFlight({ url, rect })
    setStage('settled')
    timersRef.current.push(window.setTimeout(() => {
      setStage('expanding')
      paramsRef.current.onSettledEnter(token, face)
    }, SETTLED_PRESENTATION_MS))
  }, [clearScheduled])

  /**
   * The full-size original finished loading. Fade it in over the warm medium
   * cover for one short opacity crossfade, then retire the warm layer. Without
   * warm art there is nothing to crossfade and the image simply presents.
   */
  const markOriginalReady = useCallback((img?: HTMLImageElement) => {
    if (warmUrlRef.current == null || originalReadyRef.current) return
    const present = () => {
      if (warmUrlRef.current == null || originalReadyRef.current) return
      originalReadyRef.current = true
      setOriginalReady(true)
      const fade = paramsRef.current.reducedMotion ? 0 : COVER_CROSSFADE_MS
      timersRef.current.push(window.setTimeout(() => {
        warmUrlRef.current = null
        setWarmCover(null)
      }, fade))
    }
    // `load` means the bytes arrived; `decode` means the browser can paint the
    // original now. Upgrade only after the latter so the crossfade never
    // reveals a half-decoded frame (issue #6638).
    if (img?.decode) {
      try {
        void img.decode().then(present, present)
        return
      } catch {
        // A synchronous throw means decode is unusable here; present directly
        // instead of leaving the warm cover stuck over the original.
      }
    }
    present()
  }, [])

  /** Remember the Rate artwork bounds before an exit mutation changes the DOM. */
  const noteRatingExit = useCallback((identity: SettledFaceIdentity) => {
    // A Rate view without artwork still has a workspace; reuse the captured
    // source geometry so the reverse path is never skipped (missing art).
    const rect = readRateRect() ?? forwardRectRef.current
    const url = warmUrlRef.current ?? forwardUrlRef.current
    if (!rect || !url) {
      exitRef.current = null
      return
    }
    exitRef.current = { identity, rect, url }
  }, [])

  const finishFlight = useCallback(() => {
    setFlight(null)
    setStage((current) => (current === 'expanding' ? 'rating' : current))
  }, [])

  useEffect(() => {
    const wasRating = wasRatingRef.current
    wasRatingRef.current = isRatingView
    if (!wasRating || isRatingView) return

    const exit = exitRef.current
    exitRef.current = null
    if (!exit || paramsRef.current.reducedMotion) {
      reset()
      return
    }

    // The pool used here is the freshly committed one, never the cached pool
    // that produced the original offer. A removed face returns directly: there
    // is no face to animate toward, so a decorative fade would only delay the
    // die (issue #6638).
    const face = faceForSettledIdentity(paramsRef.current.pool, exit.identity)
    if (face == null) {
      reset()
      return
    }

    setReverseTargetFace(face)
    setStage('reversing')
    framesRef.current.push(window.requestAnimationFrame(() => {
      const target = readDieRect(face)
      if (!target) {
        reset()
        return
      }
      setReverseFlight({ url: exit.url, rect: exit.rect, targetRect: target })
    }))
  }, [isRatingView, reset])

  useEffect(() => {
    // A forward transport is already cancelable by its own resize listener and
    // must keep the warm Rate art; only the reverse flight is invalidated by a
    // viewport change (the destination face may no longer be where it was).
    if (stage !== 'reversing') return
    const onResize = () => reset()
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [stage, reset])

  useEffect(() => clearScheduled, [clearScheduled])

  return {
    stage,
    flight,
    warmCover,
    originalReady,
    reverseFlight,
    reverseTargetFace,
    beginSettledPresentation,
    markOriginalReady,
    noteRatingExit,
    finishFlight,
    finishReverse: reset,
  }
}
