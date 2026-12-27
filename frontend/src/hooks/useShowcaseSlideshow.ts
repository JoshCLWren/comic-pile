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
   * Pause only the automatic timer while a staged scene resolves, without
   * changing the playing state shown by the controls (#7225).
   */
  holdAutoAdvance?: boolean
  /**
   * Changes when a visible scene commits; restarts the cadence so the next
   * automatic advance waits a full interval after the commit (#7225).
   */
  commitKey?: string | number
  /**
   * Scene keys in order. When given, the current scene stays current while
   * pages are added or dropped around it (#6869).
   */
  keys?: string[]
  /** Timed steps only rotate loaded scenes; explicit Next can still request a page. */
  autoPage?: boolean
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
  /** True when consecutive empty or failed pages stopped the rotation. */
  stalled: boolean
  next: () => void
  previous: () => void
  togglePlayPause: () => void
  /** Leave the terminal state and start a new exhibition. */
  retry: () => void
  /** Pause because of hover/focus interaction. */
  onInteractionStart: () => void
  /** Resume after hover/focus interaction unless explicitly paused. */
  onInteractionEnd: () => void
  /** Repoint the slideshow at a given scene (used to re-sync with the committed wall). */
  setIndex: (index: number) => void
}

function clampIndex(index: number, count: number): number {
  if (count <= 0) return 0
  return ((index % count) + count) % count
}

const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)'

/**
 * Consecutive pages that added no visible scene before the showcase stops.
 * A page whose covers all failed to load is indistinguishable from an empty
 * page here, so both count toward the same bound (#6869).
 */
const MAX_EMPTY_PAGES = 3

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
  holdAutoAdvance = false,
  commitKey,
  keys,
  paging,
  autoPage = true,
}: UseShowcaseSlideshowOptions): UseShowcaseSlideshowResult {
  const [index, setIndex] = useState(0)
  /** A manual step may page while paused. Automatic steps must still be allowed on arrival. */
  const [waiting, setWaiting] = useState<'auto' | 'manual' | null>(null)
  const [stalled, setStalled] = useState(false)
  const [explicitlyPaused, setExplicitlyPaused] = useState(false)
  const [interactionPaused, setInteractionPaused] = useState(false)
  const [hiddenPaused, setHiddenPaused] = useState(() => document.visibilityState === 'hidden')
  const [systemReducedMotion, setSystemReducedMotion] = useState(prefersReducedMotion)
  const interactionCountRef = useRef(0)
  const stepRef = useRef<(direction: 1 | -1) => void>(() => {})
  /** Consecutive pages that produced no visible scene. */
  const emptyPagesRef = useRef(0)
  /** Visible count when the awaited page was requested; 0 means no scene was current. */
  const waitingFromCountRef = useRef(0)
  /** The awaited request restarts the exhibition instead of loading a page. */
  const waitingForRestartRef = useRef(false)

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
    // A new exhibition (a new seed) starts from its first scene with its own
    // empty-page budget, so an exhausted showcase is retryable again.
    setPreviousExhibition(exhibition)
    setIndex(0)
    setWaiting(null)
    emptyPagesRef.current = 0
    setStalled(false)
  }

  useEffect(() => {
    if (keys) return
    setIndex((current) => clampIndex(current, count))
  }, [count, keys])

  // Paged exhibitions keep advancing past a one-scene page into the next.
  // An empty visible set still pages: all covers may have failed on this page.
  const pagesBeyond = paging !== undefined && !paging.isSinglePage
  const canAutoAdvance = useMemo(
    () =>
      (count > 1 || (autoPage && pagesBeyond && !stalled)) &&
      !explicitlyPaused &&
      !interactionPaused &&
      !hiddenPaused &&
      !reducedMotion &&
      !suspended,
    [count, autoPage, pagesBeyond, stalled, explicitlyPaused, interactionPaused, hiddenPaused, reducedMotion, suspended],
  )

  const step = useCallback(
    (direction: 1 | -1, origin: 'manual' | 'auto' = 'manual') => {
      if (!paging || (origin === 'auto' && !autoPage)) {
        setIndex((current) => clampIndex(current + direction, count))
        return
      }
      if (direction === -1) {
        setWaiting(null)
        // Bounded history: stop at the oldest retained scene.
        setIndex((current) => Math.max(0, Math.min(current, count - 1) - 1))
        return
      }
      if (origin === 'manual' && stalled) {
        // A deliberate step is the retry after the terminal state.
        emptyPagesRef.current = 0
        setStalled(false)
      }
      if (index < count - 1) {
        setIndex((current) => Math.min(current + 1, count - 1))
        return
      }
      // Keep the current scene on screen while the next page resolves.
      if (paging.isLoading || waiting) return
      waitingFromCountRef.current = count
      if (paging.hasMore) {
        waitingForRestartRef.current = false
        setWaiting(origin)
        paging.loadMore()
      } else if (paging.isSinglePage) {
        setIndex(0)
      } else {
        // A new seed resets the index. A failed restart must wait for another step.
        waitingForRestartRef.current = true
        setWaiting(origin)
        paging.restart()
      }
    },
    [count, index, paging, waiting, stalled, autoPage],
  )

  useEffect(() => {
    if (!waiting || !paging) return
    if (hiddenPaused || suspended || (waiting === 'auto' && !canAutoAdvance)) {
      setWaiting(null)
      return
    }
    if (paging.isLoading) return
    const fromCount = waitingFromCountRef.current
    if (count > 0 && (fromCount === 0 || index < count - 1)) {
      // The awaited page was consumed: move onto its first visible scene.
      emptyPagesRef.current = 0
      setWaiting(null)
      setIndex(fromCount === 0 ? 0 : index + 1)
      return
    }
    // The page produced nothing visible: it was empty, exhausted, or every
    // cover failed. Count it against the bound, then try the next page.
    emptyPagesRef.current += 1
    if (emptyPagesRef.current >= MAX_EMPTY_PAGES) {
      setWaiting(null)
      setStalled(true)
      return
    }
    if (waitingForRestartRef.current) {
      // One restart per step; the next interval or a manual step retries.
      setWaiting(null)
      return
    }
    if (paging.hasMore) {
      waitingFromCountRef.current = count
      paging.loadMore()
    } else {
      setWaiting(null)
      if (!paging.isSinglePage) {
        waitingFromCountRef.current = count
        waitingForRestartRef.current = true
        setWaiting(autoPage ? 'auto' : waiting)
        paging.restart()
      }
    }
  }, [count, index, paging, waiting, hiddenPaused, suspended, canAutoAdvance, autoPage])

  useEffect(() => {
    stepRef.current = (direction) => step(direction, 'auto')
  }, [step])

  useEffect(() => {
    if (!canAutoAdvance || holdAutoAdvance) return
    if (typeof window === 'undefined') return
    const id = window.setInterval(() => stepRef.current(1), intervalMs)
    return () => window.clearInterval(id)
  }, [canAutoAdvance, holdAutoAdvance, intervalMs, commitKey])

  const next = useCallback(() => step(1), [step])
  const previous = useCallback(() => step(-1), [step])

  const togglePlayPause = useCallback(() => {
    if (explicitlyPaused) {
      // Resuming is a deliberate retry after the terminal state.
      emptyPagesRef.current = 0
      setStalled(false)
    }
    setExplicitlyPaused((current) => !current)
  }, [explicitlyPaused])

  const retry = useCallback(() => {
    emptyPagesRef.current = 0
    setStalled(false)
    setWaiting(null)
    paging?.restart()
  }, [paging])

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
    stalled,
    next,
    previous,
    togglePlayPause,
    retry,
    onInteractionStart,
    onInteractionEnd,
    setIndex,
  }
}
