import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { CSSProperties, KeyboardEvent, PointerEvent, RefObject } from 'react'
import { BREAKPOINTS, useMatchMedia } from '../utils/responsive'

/** Offset of a floating panel from the place its layout gives it, in CSS px. */
export interface FloatingOffset {
  x: number
  y: number
}

interface Box {
  left: number
  top: number
  width: number
  height: number
}

interface Viewport {
  width: number
  height: number
}

interface DragStart {
  pointerId: number
  clientX: number
  clientY: number
  origin: FloatingOffset
}

/** Gap kept between a moved panel and every viewport edge. */
export const FLOATING_PANEL_MARGIN = 8
/** Arrow-key step; Shift moves by the larger step. */
export const FLOATING_PANEL_STEP = 16
export const FLOATING_PANEL_LARGE_STEP = 64
/** Moving is a desktop affordance: below `md` the panel keeps its sheet placement. */
const FLOATING_PANEL_QUERY = `(min-width: ${BREAKPOINTS.md}px)`

const ORIGIN: FloatingOffset = { x: 0, y: 0 }

const KEY_DIRECTIONS = new Map<string, FloatingOffset>([
  ['ArrowLeft', { x: -1, y: 0 }],
  ['ArrowRight', { x: 1, y: 0 }],
  ['ArrowUp', { x: 0, y: -1 }],
  ['ArrowDown', { x: 0, y: 1 }],
])

function clampAxis(value: number, start: number, size: number, limit: number): number {
  const min = FLOATING_PANEL_MARGIN - start
  const max = limit - FLOATING_PANEL_MARGIN - size - start
  // A panel larger than the viewport keeps its leading edge visible.
  return max < min ? min : Math.min(max, Math.max(min, value))
}

/**
 * Clamp `next` so the panel, whose unmoved box is `base`, stays inside the
 * viewport with a small margin on every side.
 */
export function clampFloatingOffset(next: FloatingOffset, base: Box, viewport: Viewport): FloatingOffset {
  return {
    x: clampAxis(next.x, base.left, base.width, viewport.width),
    y: clampAxis(next.y, base.top, base.height, viewport.height),
  }
}

function sameOffset(a: FloatingOffset, b: FloatingOffset): boolean {
  return a.x === b.x && a.y === b.y
}

/**
 * Pointer and keyboard positioning for an opt-in floating dialog panel (#6874).
 * The offset is a transform on top of the panel's normal layout, so closing,
 * resizing below `md` or resetting returns it to that placement. Every move is
 * clamped against the live viewport, and a viewport or panel resize re-clamps
 * the current offset so the panel cannot be stranded offscreen.
 */
export function useFloatingPanelPosition(panelRef: RefObject<HTMLElement | null>, enabled: boolean) {
  const isWide = useMatchMedia(FLOATING_PANEL_QUERY)
  const isMovable = enabled && isWide
  const [offset, setOffset] = useState<FloatingOffset>(ORIGIN)
  const [isDragging, setIsDragging] = useState(false)
  // The offset the DOM currently paints; the panel's unmoved box is its live
  // rect minus this, even when several pointer moves land before a commit.
  const appliedRef = useRef<FloatingOffset>(ORIGIN)
  const dragRef = useRef<DragStart | null>(null)

  useLayoutEffect(() => {
    appliedRef.current = isMovable ? offset : ORIGIN
  })

  const moveTo = useCallback((next: FloatingOffset) => {
    const rect = panelRef.current?.getBoundingClientRect()
    if (!rect) return
    const applied = appliedRef.current
    const base = { left: rect.left - applied.x, top: rect.top - applied.y, width: rect.width, height: rect.height }
    // The layout viewport without scrollbars is the area the panel must stay in.
    const { clientWidth, clientHeight } = document.documentElement
    const clamped = clampFloatingOffset(next, base, { width: clientWidth, height: clientHeight })
    setOffset(current => (sameOffset(current, clamped) ? current : clamped))
  }, [panelRef])

  const reset = useCallback(() => setOffset(ORIGIN), [])

  // Closing or dropping below `md` forgets the move, so the next open starts
  // from the normal placement.
  useEffect(() => {
    if (isMovable) return
    dragRef.current = null
    setIsDragging(false)
    setOffset(ORIGIN)
  }, [isMovable])

  useEffect(() => {
    if (!isMovable) return
    // The unshifted layout already fits. Ignore the first observer delivery
    // while the opening animation temporarily transforms that layout.
    const reclamp = () => {
      if (!sameOffset(appliedRef.current, ORIGIN)) moveTo(appliedRef.current)
    }
    window.addEventListener('resize', reclamp)
    const panel = panelRef.current
    const observer = panel && 'ResizeObserver' in window ? new ResizeObserver(reclamp) : null
    if (panel) observer?.observe(panel)
    return () => {
      window.removeEventListener('resize', reclamp)
      observer?.disconnect()
    }
  }, [isMovable, moveTo, panelRef])

  const onPointerDown = useCallback((event: PointerEvent<HTMLElement>) => {
    if (!isMovable || event.button !== 0) return
    // Header buttons (close, reset) keep their own click behaviour; only the
    // grip itself may start a drag.
    if (event.target instanceof Element && event.target.closest('button:not([data-drag-grip])')) return
    // No text selection or focus change while the panel is held.
    event.preventDefault()
    event.currentTarget.setPointerCapture?.(event.pointerId)
    dragRef.current = {
      pointerId: event.pointerId,
      clientX: event.clientX,
      clientY: event.clientY,
      origin: appliedRef.current,
    }
    setIsDragging(true)
  }, [isMovable])

  const onPointerMove = useCallback((event: PointerEvent<HTMLElement>) => {
    const drag = dragRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    moveTo({
      x: drag.origin.x + event.clientX - drag.clientX,
      y: drag.origin.y + event.clientY - drag.clientY,
    })
  }, [moveTo])

  const endDrag = useCallback((event: PointerEvent<HTMLElement>) => {
    const drag = dragRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    dragRef.current = null
    setIsDragging(false)
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId)
    }
  }, [])

  const onMoveKeyDown = useCallback((event: KeyboardEvent<HTMLElement>) => {
    if (!isMovable) return
    if (event.key === 'Home') {
      event.preventDefault()
      reset()
      return
    }
    const direction = KEY_DIRECTIONS.get(event.key)
    if (!direction) return
    event.preventDefault()
    const step = event.shiftKey ? FLOATING_PANEL_LARGE_STEP : FLOATING_PANEL_STEP
    const applied = appliedRef.current
    moveTo({ x: applied.x + direction.x * step, y: applied.y + direction.y * step })
  }, [isMovable, moveTo, reset])

  const style: CSSProperties | undefined = isMovable && !sameOffset(offset, ORIGIN)
    ? { transform: `translate(${offset.x}px, ${offset.y}px)` }
    : undefined

  return {
    isMovable,
    isDragging,
    isMoved: isMovable && !sameOffset(offset, ORIGIN),
    style,
    reset,
    onMoveKeyDown,
    handleProps: {
      onPointerDown,
      onPointerMove,
      onPointerUp: endDrag,
      onPointerCancel: endDrag,
    },
  }
}
