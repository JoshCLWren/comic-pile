import { useEffect, useRef } from 'react'
import ImageWithLoading from '../../../components/ImageWithLoading'
import { isFunction } from '../../../utils/runtimeChecks'
import { COVER_TRANSPORT_MS, type TransitionRect } from '../rateTransition'

export interface CoverFlightState {
  /** Exact client-side cover URL from the authoritative card projection; never proxied. */
  url: string
  /** Rectangle of the actual source (settled die face or Rate artwork). */
  rect: TransitionRect
  /** Optional explicit destination; the resolved workspace bounds are the default. */
  targetRect?: TransitionRect | null
}

interface CoverFlightProps {
  flight: CoverFlightState
  direction?: 'forward' | 'reverse'
  /**
   * Resolve the destination in the DOM at animation time. The destination only
   * exists after Rate opens, so it cannot be measured when the flight is
   * scheduled.
   */
  resolveTarget?: () => TransitionRect | null
  onDone: () => void
}

/**
 * Web Animations is an optional browser capability (it is absent in jsdom and
 * older browsers). `isFunction` decodes the DOM method at the boundary instead
 * of narrowing a representation with `typeof`: the checked invariant is that a
 * function found here is `Element.animate`, which accepts keyframes/options. A
 * missing implementation is not an error — the decorative flight is skipped.
 */
function canAnimate(node: HTMLElement): boolean {
  return isFunction(node.animate)
}

function inParentSpace(rect: TransitionRect, origin: TransitionRect): TransitionRect {
  return {
    left: rect.left - origin.left,
    top: rect.top - origin.top,
    width: rect.width,
    height: rect.height,
  }
}

/**
 * Expands the exact settled face artwork from its real rectangle into the Rate
 * workspace, and reverses it toward the same issue's face on exit (#6031).
 * The flight is decorative only: it never decides the winning issue and never
 * delays a committed mutation. A resize, navigation or unmount terminates it
 * immediately so no stale overlay can trap the reader.
 */
export function CoverFlight({
  flight,
  direction = 'forward',
  resolveTarget,
  onDone,
}: CoverFlightProps) {
  const flightRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const node = flightRef.current
    /* v8 ignore start */
    if (node == null) {
      onDone()
      return
    }
    /* v8 ignore stop */
    if (!canAnimate(node)) {
      onDone()
      return
    }

    const parentRect = node.parentElement?.getBoundingClientRect()
    if (parentRect == null || parentRect.width === 0) {
      onDone()
      return
    }
    const origin: TransitionRect = {
      left: parentRect.left,
      top: parentRect.top,
      width: parentRect.width,
      height: parentRect.height,
    }
    const target = flight.targetRect ?? resolveTarget?.() ?? origin
    if (target.width === 0) {
      onDone()
      return
    }

    const from = inParentSpace(flight.rect, origin)
    const to = inParentSpace(target, origin)
    const animation = node.animate(
      [
        {
          left: `${from.left}px`,
          top: `${from.top}px`,
          width: `${from.width}px`,
          height: `${from.height}px`,
          borderRadius: direction === 'forward' ? '5px' : '0px',
          opacity: 1,
        },
        {
          left: `${to.left}px`,
          top: `${to.top}px`,
          width: `${to.width}px`,
          height: `${to.height}px`,
          borderRadius: direction === 'forward' ? '0px' : '5px',
          // The warm Rate background already occupies the destination, so the
          // transport fades into it instead of punching a blank frame (#6638).
          opacity: 0,
        },
      ],
      { duration: COVER_TRANSPORT_MS, easing: 'cubic-bezier(.22,.61,.36,1)', fill: 'forwards' },
    )

    let finished = false
    const finish = () => {
      if (finished) return
      finished = true
      onDone()
    }
    void animation.finished.then(finish, finish)
    window.addEventListener('resize', finish)
    return () => {
      window.removeEventListener('resize', finish)
      animation.cancel()
    }
  }, [flight, direction, resolveTarget, onDone])

  return (
    <div
      ref={flightRef}
      className="roll-cover-flight"
      data-testid="roll-cover-flight"
      data-direction={direction}
      aria-hidden="true"
    >
      <ImageWithLoading
        src={flight.url}
        alt=""
        loading="eager"
        className="roll-cover-flight-art"
        showSpinner={false}
        transitionDurationMs={0}
      />
    </div>
  )
}
