import { useCallback, useEffect, useRef, useState } from 'react'
import type { DiceFaceArt } from '../../components/diceTypes'
import { coverUrlForHeroFallback, getCoverImage, preloadCoverImage } from '../../utils/coverImageSource'
import { isFunction } from '../../utils/runtimeChecks'
import type { CoverFlightState } from './components/CoverFlight'
import {
  COVER_CROSSFADE_MS,
  coverUrlForSettledFace,
  faceForSettledIdentity,
  isDieFaceHeroPending,
  readDieFaceCoverSrc,
  readDieRect,
  readDieVisibleRect,
  readRateRect,
  type SettledFaceIdentity,
  type TransitionPoolEntry,
  type TransitionRect,
} from './rateTransition'

/** Presentation-only pause after a real settle, never a substitute for it. */
export const SETTLED_PRESENTATION_MS = 700
/** Bounded frames to wait for the reverse target face to become visible. */
const REVERSE_TARGET_MAX_FRAMES = 12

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
 * A same-issue cover is captured at settle and kept as the Rate background
 * while the full-size original decodes: the projected face art paints first,
 * and the hero variant replaces it only once it loaded and decoded. The
 * original upgrades with an opacity-only crossfade; a failed original leaves
 * the warm art in place instead of a blank surface or a spinner over artwork.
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
  // Every settle and reset owns a generation. Async hero/original work
  // captures it so a late completion can never mutate a later transition.
  const generationRef = useRef(0)

  const clearScheduled = useCallback(() => {
    for (const timer of timersRef.current) window.clearTimeout(timer)
    for (const frame of framesRef.current) window.cancelAnimationFrame(frame)
    timersRef.current = []
    framesRef.current = []
  }, [])

  const reset = useCallback(() => {
    generationRef.current += 1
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

  /**
   * Resolve warm art that is provably paintable right now. A URL is not proof
   * that an image loaded: only a complete image with intrinsic dimensions in
   * the shared cache may seed the warm layer (#6638, #7087).
   */
  const readyCoverUrl = useCallback((url: string | null): string | null => {
    if (url == null) return null
    const image = getCoverImage(url)
    return image != null && image.complete && image.naturalWidth > 0 ? url : null
  }, [])

  /**
   * Upgrade the warm layer to the hero variant only after it loaded and
   * decoded. A stale generation (new settle or reset) is ignored, and a failed
   * load or decode keeps the already-painted face art (#6638, #7087).
   */
  const upgradeWarmCover = useCallback(async (url: string, generation: number) => {
    const image = getCoverImage(url)
    if (image == null) return
    await preloadCoverImage(url)
    if (generationRef.current !== generation || image.naturalWidth === 0) return
    if (isFunction(image.decode)) {
      try {
        await image.decode()
      } catch {
        return
      }
    }
    if (generationRef.current !== generation) return
    if (warmUrlRef.current == null || originalReadyRef.current) return
    warmUrlRef.current = url
    setWarmCover(url)
  }, [])

  /** Start the brief upright-face presentation after a genuine renderer settle. */
  const beginSettledPresentation = useCallback((
    token: number,
    face: number,
    _identity: SettledFaceIdentity,
  ) => {
    if (pendingRef.current?.token === token) return
    pendingRef.current = { token, face }
    clearScheduled()
    generationRef.current += 1
    const generation = generationRef.current

    const { reducedMotion: skipMotion, faceArt: art, onSettledEnter: enter } = paramsRef.current
    const heroUrl = coverUrlForSettledFace(art, face)
    const paintedUrl = readDieFaceCoverSrc(face)
    // A medium cover painted while the hero is pending is only a stand-in: Rate
    // keeps it warm and still upgrades to the hero.
    const paintedFeatureFallback = paintedUrl !== null
      && paintedUrl === coverUrlForHeroFallback(heroUrl)
      && !isDieFaceHeroPending(face)
    const warmUrl = paintedFeatureFallback ? paintedUrl : readyCoverUrl(heroUrl) ?? paintedUrl
    const faceRect = readDieRect(face)
    const visibleRect = readDieVisibleRect(face)
    warmUrlRef.current = warmUrl
    originalReadyRef.current = false
    setWarmCover(warmUrl)
    setOriginalReady(false)
    // The hero variant is still preloaded when the painted face art stands
    // in for it now; the upgrade is opacity-only at the shared rectangle.
    if (heroUrl != null && heroUrl !== warmUrl && !paintedFeatureFallback) {
      void upgradeWarmCover(heroUrl, generation)
    }

    // If the settled face is not visible there is nothing readable to hold on.
    if (!visibleRect) {
      enter(token, face)
      setStage('rating')
      return
    }

    // Keep the settled face readable before revealing the pick (#7388). The
    // decorative cover flight is optional; the pause is not.
    const canFly = !skipMotion && !!warmUrl && !!faceRect
    forwardUrlRef.current = warmUrl
    forwardRectRef.current = faceRect ?? visibleRect
    if (canFly && faceRect) setFlight({ url: warmUrl, rect: faceRect })
    setStage('settled')
    timersRef.current.push(window.setTimeout(() => {
      if (canFly) {
        setStage('expanding')
      } else {
        setStage('rating')
      }
      paramsRef.current.onSettledEnter(token, face)
    }, SETTLED_PRESENTATION_MS))
  }, [clearScheduled, readyCoverUrl, upgradeWarmCover])

  /**
   * The full-size original finished loading. Fade it in over the warm hero
   * cover for one short opacity crossfade, then retire the warm layer. Without
   * warm art there is nothing to crossfade and the image simply presents.
   */
  const markOriginalReady = useCallback((img?: HTMLImageElement) => {
    if (warmUrlRef.current == null || originalReadyRef.current) return
    const generation = generationRef.current
    const present = () => {
      if (generationRef.current !== generation) return
      if (warmUrlRef.current == null || originalReadyRef.current) return
      originalReadyRef.current = true
      setOriginalReady(true)
      const fade = paramsRef.current.reducedMotion ? 0 : COVER_CROSSFADE_MS
      timersRef.current.push(window.setTimeout(() => {
        if (generationRef.current !== generation) return
        warmUrlRef.current = null
        setWarmCover(null)
      }, fade))
    }
    // `load` means the bytes arrived; `decode` means the browser can paint the
    // original now. Upgrade only after the latter so the crossfade never
    // reveals a half-decoded frame (issue #6638).
    if (img?.decode) {
      try {
        void img.decode().then(present).catch(() => {
          // A rejected decode cannot paint the original: keep the warm cover.
        })
        return
      } catch {
        // A synchronous decode failure is not evidence the original can paint.
      }
      return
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
    // The presentation face is committed on the next render, so the exact face
    // may not be front-facing in the first frame. Wait a bounded number of
    // frames for it; if it never becomes visible, return directly (#6638).
    const generation = generationRef.current
    let attempt = 0
    const waitForVisibleTarget = () => {
      if (generationRef.current !== generation) return
      const target = readDieRect(face)
      if (target) {
        setReverseFlight({ url: exit.url, rect: exit.rect, targetRect: target })
        return
      }
      if (attempt >= REVERSE_TARGET_MAX_FRAMES) {
        reset()
        return
      }
      attempt += 1
      framesRef.current.push(window.requestAnimationFrame(waitForVisibleTarget))
    }
    framesRef.current.push(window.requestAnimationFrame(waitForVisibleTarget))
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
