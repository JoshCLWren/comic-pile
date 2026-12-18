import { useCallback, useLayoutEffect, useRef } from 'react'
import { requestSemanticScroll } from '../../scroll/scrollCoordinator'
import { isFunction } from '../../utils/runtimeChecks'
import type { RatingExitIntent } from './rateTransition'

/**
 * Resolve the scroll behavior for Roll-page viewport transitions. Smooth
 * scrolling is the playful default while the reader has not asked to reduce
 * motion; `prefers-reduced-motion` falls back to an instant anchor so the
 * transition still lands on the target without the animation.
 */
function scrollBehavior(): 'auto' | 'smooth' {
  return typeof window !== 'undefined'
    && isFunction(window.matchMedia)
    && window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ? 'auto'
    : 'smooth'
}

interface UseRollViewportParams {
  isRatingView: boolean
  /**
   * Reads and consumes the exit intent recorded by the Rate workspace. Called
   * only when the workspace actually closes, so a failed save that leaves Rate
   * open cannot spend the intent.
   */
  takeExitIntent?: () => RatingExitIntent
}

/**
 * Explicit semantic scrolling for the Roll dice/rating transition (#2582).
 *
 * This is the narrow feature-scroll exception to route scroll ownership: the
 * scroll only fires for an intentional in-page product transition and is
 * routed through `requestSemanticScroll` so it can never race an actively
 * settling route restore — a deferred transition applies once the restore
 * ends instead of fighting it.
 */
export function useRollViewport({ isRatingView, takeExitIntent }: UseRollViewportParams) {
  const mainDieRef = useRef<HTMLButtonElement>(null)
  const ratingViewTopRef = useRef<HTMLDivElement>(null)
  const prevIsRatingViewRef = useRef(isRatingView)

  const scrollToDice = useCallback(() => {
    requestSemanticScroll(() => {
      mainDieRef.current?.scrollIntoView({ behavior: scrollBehavior(), block: 'start' })
    })
  }, [])

  const scrollToRatingStart = useCallback((behavior: 'auto' | 'smooth' = scrollBehavior()) => {
    requestSemanticScroll(() => {
      ratingViewTopRef.current?.scrollIntoView({ behavior, block: 'start' })
    })
  }, [])

  // Layout effect: exit scrolls must be issued before the first painted Roll
  // frame (#7301). Saving from a non-zero Rate scroll offset leaves the page
  // scrolled down; a post-paint scroll would briefly show the clipped stage,
  // and a committed save must land instantly instead of animating there.
  useLayoutEffect(() => {
    const wasRatingView = prevIsRatingViewRef.current
    const entersRatingView = isRatingView && !wasRatingView
    prevIsRatingViewRef.current = isRatingView

    if (wasRatingView && !isRatingView) {
      // A committed save anchors instantly: the die must be in position on the
      // first visible Roll frame. Dismissals keep the playful smooth return
      // (instant only under reduced motion). Both keep the single-owner
      // semantic-scroll contract: no timer and no competing scroll call.
      const committed = takeExitIntent?.() === 'committed'
      requestSemanticScroll(() => {
        mainDieRef.current?.scrollIntoView({
          behavior: committed ? 'auto' : scrollBehavior(),
          block: 'start',
        })
      })
      return
    }
    if (entersRatingView) {
      scrollToRatingStart()
    }
  }, [isRatingView, scrollToRatingStart, takeExitIntent])

  return { mainDieRef, ratingViewTopRef, scrollToDice, scrollToRatingStart }
}
