import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { matchesMediaQuery, subscribeMediaQuery } from '../utils/mediaQuery'

export interface UseShowcaseSlideshowOptions {
  /** Number of exhibits in the rotation (one per creator scene). */
  count: number
  /** Auto-advance interval in milliseconds (12-15s recommended). */
  intervalMs?: number
  /** Override reduced-motion preference (used by tests). */
  reducedMotion?: boolean
  /** Pause auto-advance without unmounting (e.g. Roll in progress). */
  suspended?: boolean
  /**
   * Scene keys in order. When given, the current scene stays current while
   * pages are added or dropped around it (#6869).
   */
  keys?: string[]
  /** Paged traversal (#6869); without it the rotation wraps around. */
  paging?: ShowcaseSlideshowPaging
}

export interface ShowcaseSlideshowPaging {
  /** Another page of this exhibition can be loaded. */
  hasMore: boolean
  /** A page (or a new exhibition) is loading. */
  isLoading: boolean
  /** The exhibition fits on one page, so it wraps instead of restarting. */
  isSinglePage: boolean
  /** Changes when a new exhibition replaces the current one. */
  exhibition: number | undefined
  loadMore: () => void
  restart: () => void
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

const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)'

function prefersReducedMotion(): boolean {
  return matchesMediaQuery(REDUCED_MOTION_QUERY)
}

/**
 * Slideshow controller for the creator showcase.
 *
 * Auto-advances every 12-15s when allowed. With `paging`, stepping past the
 * last loaded scene asks for the next page (or a new exhibition once this one
 * is exhausted) and keeps the current scene until it arrives; in-page steps
 * never fetch. Pauses on hover/focus, hidden
 * document, unmount, and prefers-reduced-motion. An explicit pause is never
 * auto-resumed by visibility or interaction changes.
 */
export function useShowcaseSlideshow({
  count,
  intervalMs = 13000,
  reducedMotion: reducedMotionOverride,
  suspended = false,
  keys,
  paging,
}: UseShowcaseSlideshowOptions): UseShowcaseSlideshowResult {
  const [index, setIndex] = useState(0)
  /** A manual step may page while paused. Automatic steps must still be allowed on arrival. */
  const [waiting, setWaiting] = useState<'auto' | 'manual' | null>(null)
  const [explicitlyPaused, setExplicitlyPaused] = useState(false)
  const [interactionPaused, setInteractionPaused] = useState(false)
  const [hiddenPaused, setHiddenPaused] = useState(() => document.visibilityState === 'hidden')
  const [systemReducedMotion, setSystemReducedMotion] = useState(prefersReducedMotion)
  const interactionCountRef = useRef(0)
  const stepRef = useRef<(direction: 1 | -1) => void>(() => {})

  const reducedMotion = reducedMotionOverride ?? systemReducedMotion

  useEffect(() => {
    if (reducedMotionOverride !== undefined) return
    return subscribeMediaQuery(REDUCED_MOTION_QUERY, setSystemReducedMotion)
  }, [reducedMotionOverride])

  useEffect(() => {
    const update = () => setHiddenPaused(document.visibilityState === 'hidden')
    update()
    document.addEventListener('visibilitychange', update)
    return () => document.removeEventListener('visibilitychange', update)
  }, [])

  const [previousKeys, setPreviousKeys] = useState(keys)
  if (keys !== previousKeys) {
    // Keep the same scene current when pages are added or dropped around it.
    setPreviousKeys(keys)
    if (keys && previousKeys) {
      const currentKey = previousKeys[clampIndex(index, previousKeys.length)]
      const at = currentKey === undefined ? -1 : keys.indexOf(currentKey)
      setIndex(at >= 0 ? at : clampIndex(index, keys.length))
    }
  }

  const exhibition = paging?.exhibition
  const [previousExhibition, setPreviousExhibition] = useState(exhibition)
  if (exhibition !== previousExhibition) {
    // A new exhibition starts from its first scene.
    setPreviousExhibition(exhibition)
    setIndex(0)
    setWaiting(null)
  }

  useEffect(() => {
    if (keys) return
    setIndex((current) => clampIndex(current, count))
  }, [count, keys])

  // Paged exhibitions keep advancing past a one-scene page into the next.
  const pagesBeyond = paging !== undefined && !paging.isSinglePage
  const canAutoAdvance = useMemo(
    () =>
      (count > 1 || (pagesBeyond && count > 0)) &&
      !explicitlyPaused &&
      !interactionPaused &&
      !hiddenPaused &&
      !reducedMotion &&
      !suspended,
    [count, pagesBeyond, explicitlyPaused, interactionPaused, hiddenPaused, reducedMotion, suspended],
  )

  const step = useCallback(
    (direction: 1 | -1, origin: 'manual' | 'auto' = 'manual') => {
      if (!paging) {
        setIndex((current) => clampIndex(current + direction, count))
        return
      }
      if (direction === -1) {
        setWaiting(null)
        // Bounded history: stop at the oldest retained scene.
        setIndex((current) => Math.max(0, Math.min(current, count - 1) - 1))
        return
      }
      if (index < count - 1) {
        setIndex((current) => Math.min(current + 1, count - 1))
        return
      }
      // Keep the current scene on screen while the next page resolves.
      if (paging.isLoading || waiting) return
      if (paging.hasMore) {
        setWaiting(origin)
        paging.loadMore()
      } else if (paging.isSinglePage) {
        setIndex(0)
      } else {
        // A new seed resets the index. A failed restart must wait for another step.
        paging.restart()
      }
    },
    [count, index, paging, waiting],
  )

  useEffect(() => {
    if (!waiting || !paging) return
    if (hiddenPaused || suspended || (waiting === 'auto' && !canAutoAdvance)) {
      setWaiting(null)
      return
    }
    if (paging.isLoading) return
    if (index < count - 1) {
      // The awaited page arrived with scenes: move onto its first one.
      setWaiting(null)
      setIndex(index + 1)
      return
    }
    // The page arrived empty or failed: try the next page, or start over.
    if (paging.hasMore) {
      paging.loadMore()
    } else {
      setWaiting(null)
      if (!paging.isSinglePage) paging.restart()
    }
  }, [count, index, paging, waiting, hiddenPaused, suspended, canAutoAdvance])

  useEffect(() => {
    stepRef.current = (direction) => step(direction, 'auto')
  }, [step])

  useEffect(() => {
    if (!canAutoAdvance) return
    if (typeof window === 'undefined') return
    const id = window.setInterval(() => stepRef.current(1), intervalMs)
    return () => window.clearInterval(id)
  }, [canAutoAdvance, intervalMs])

  const next = useCallback(() => step(1), [step])
  const previous = useCallback(() => step(-1), [step])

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
