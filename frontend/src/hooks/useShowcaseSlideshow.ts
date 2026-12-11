import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

export interface UseShowcaseSlideshowOptions {
  /** Number of items in the active scene. */
  count: number
  /** Auto-advance interval in milliseconds (12-15s recommended). */
  intervalMs?: number
  /** Override reduced-motion preference (used by tests). */
  reducedMotion?: boolean
}

export interface UseShowcaseSlideshowResult {
  index: number
  /** True when auto-advance is currently allowed. */
  isPlaying: boolean
  /** True when the user explicitly paused playback. */
  isExplicitlyPaused: boolean
  next: () => void
  previous: () => void
  togglePlayPause: () => void
  /** Pause because of hover/focus interaction. */
  onInteractionStart: () => void
  /** Resume after hover/focus interaction unless explicitly paused. */
  onInteractionEnd: () => void
}

function clampIndex(index: number, count: number): number {
  if (count <= 0) return 0
  return ((index % count) + count) % count
}

function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches
}

/**
 * Slideshow controller for the creator showcase.
 *
 * Auto-advances every 12-15s when allowed. Pauses on hover/focus, hidden
 * document, unmount, and prefers-reduced-motion. An explicit pause is never
 * auto-resumed by visibility or interaction changes.
 */
export function useShowcaseSlideshow({
  count,
  intervalMs = 13000,
  reducedMotion: reducedMotionOverride,
}: UseShowcaseSlideshowOptions): UseShowcaseSlideshowResult {
  const [index, setIndex] = useState(0)
  const [explicitlyPaused, setExplicitlyPaused] = useState(false)
  const [interactionPaused, setInteractionPaused] = useState(false)
  const [hiddenPaused, setHiddenPaused] = useState(() =>
    typeof document !== 'undefined' ? document.visibilityState === 'hidden' : false,
  )
  const [systemReducedMotion, setSystemReducedMotion] = useState(prefersReducedMotion)
  const interactionCountRef = useRef(0)

  const reducedMotion = reducedMotionOverride ?? systemReducedMotion

  useEffect(() => {
    if (reducedMotionOverride !== undefined) return
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return
    const media = window.matchMedia('(prefers-reduced-motion: reduce)')
    const update = () => setSystemReducedMotion(media.matches)
    update()
    if (typeof media.addEventListener === 'function') {
      media.addEventListener('change', update)
      return () => media.removeEventListener('change', update)
    }
    media.addListener(update)
    return () => media.removeListener(update)
  }, [reducedMotionOverride])

  useEffect(() => {
    if (typeof document === 'undefined') return
    const update = () => setHiddenPaused(document.visibilityState === 'hidden')
    update()
    document.addEventListener('visibilitychange', update)
    return () => document.removeEventListener('visibilitychange', update)
  }, [])

  useEffect(() => {
    setIndex((current) => clampIndex(current, count))
  }, [count])

  const canAutoAdvance = useMemo(
    () => count > 1 && !explicitlyPaused && !interactionPaused && !hiddenPaused && !reducedMotion,
    [count, explicitlyPaused, interactionPaused, hiddenPaused, reducedMotion],
  )

  useEffect(() => {
    if (!canAutoAdvance) return
    if (typeof window === 'undefined') return
    const id = window.setInterval(() => {
      setIndex((current) => clampIndex(current + 1, count))
    }, intervalMs)
    return () => window.clearInterval(id)
  }, [canAutoAdvance, count, intervalMs])

  const next = useCallback(() => {
    setIndex((current) => clampIndex(current + 1, count))
  }, [count])

  const previous = useCallback(() => {
    setIndex((current) => clampIndex(current - 1, count))
  }, [count])

  const togglePlayPause = useCallback(() => {
    setExplicitlyPaused((current) => !current)
  }, [])

  const onInteractionStart = useCallback(() => {
    interactionCountRef.current += 1
    setInteractionPaused(true)
  }, [])

  const onInteractionEnd = useCallback(() => {
    interactionCountRef.current = Math.max(0, interactionCountRef.current - 1)
    if (interactionCountRef.current === 0) {
      setInteractionPaused(false)
    }
  }, [])

  return {
    index: clampIndex(index, count),
    isPlaying: canAutoAdvance,
    isExplicitlyPaused: explicitlyPaused,
    next,
    previous,
    togglePlayPause,
    onInteractionStart,
    onInteractionEnd,
  }
}
