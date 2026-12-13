import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { RefObject } from 'react'

interface FloatingPosition {
  left: number
  top: number
}

interface DragState {
  pointerId: number
  offsetX: number
  offsetY: number
}

interface PanelBounds {
  rect: DOMRect
  width: number
  height: number
}

interface UseFloatingPanelPositionOptions {
  isOpen: boolean
  /** True only while the presentation is floating and the desktop layout is active. */
  enabled: boolean
  panelRef: RefObject<HTMLElement | null>
  /** Changes when the portal mounts, so effects can measure the attached panel. */
  overlayElement: HTMLElement | null
}

/** Keep a movable panel this far from every viewport edge. */
const FLOATING_MARGIN = 8

/** Bound a floating panel to the visible viewport, including a scaled mobile viewport. */
export function clampFloatingPosition(
  left: number,
  top: number,
  width: number,
  height: number,
): FloatingPosition {
  const viewportWidth = window.visualViewport?.width ?? window.innerWidth
  const viewportHeight = window.visualViewport?.height ?? window.innerHeight
  const maxLeft = Math.max(FLOATING_MARGIN, viewportWidth - width - FLOATING_MARGIN)
  const maxTop = Math.max(FLOATING_MARGIN, viewportHeight - height - FLOATING_MARGIN)
  return {
    left: Math.min(Math.max(left, FLOATING_MARGIN), maxLeft),
    top: Math.min(Math.max(top, FLOATING_MARGIN), maxTop),
  }
}

/** jsdom and pre-layout commits may report no box; those cannot be placed meaningfully. */
function readPanelBounds(panel: HTMLElement | null): PanelBounds | null {
  if (!panel) return null
  const rect = panel.getBoundingClientRect()
  const width = rect.width || panel.offsetWidth
  const height = rect.height || panel.offsetHeight
  return width && height ? { rect, width, height } : null
}

/**
 * Own the position, bounds and pointer/keyboard moving of a floating dialog
 * panel (#6874). Desktop-only by contract: the caller passes `enabled` from the
 * shared md breakpoint, so phones keep the ordinary bottom-sheet placement.
 */
export function useFloatingPanelPosition({
  isOpen,
  enabled,
  panelRef,
  overlayElement,
}: UseFloatingPanelPositionOptions) {
  const [position, setPosition] = useState<FloatingPosition | null>(null)
  const [hasMoved, setHasMoved] = useState(false)
  const [isDragging, setIsDragging] = useState(false)
  const dragStateRef = useRef<DragState | null>(null)

  const move = (left: number, top: number) => {
    const bounds = readPanelBounds(panelRef.current)
    if (!bounds) return
    const next = clampFloatingPosition(left, top, bounds.width, bounds.height)
    setPosition((current) =>
      current && current.left === next.left && current.top === next.top ? current : next,
    )
  }

  // A closed floating dialog reopens at its default place instead of carrying a
  // stale drag position into the next feedback session.
  useEffect(() => {
    if (isOpen) return
    setPosition(null)
    setHasMoved(false)
    setIsDragging(false)
    dragStateRef.current = null
  }, [isOpen])

  // Place the panel on first open and keep it bounded when its content (an
  // error banner or the success receipt) changes height. Returning `current`
  // when the bounds already hold makes this a no-op instead of a render loop.
  useLayoutEffect(() => {
    if (!isOpen || !enabled) return
    const bounds = readPanelBounds(panelRef.current)
    if (!bounds) return
    setPosition((current) => {
      const base = current ?? { left: bounds.rect.left, top: bounds.rect.top }
      const clamped = clampFloatingPosition(base.left, base.top, bounds.width, bounds.height)
      return current && clamped.left === current.left && clamped.top === current.top
        ? current
        : clamped
    })
  }, [enabled, isOpen, overlayElement, panelRef, position])

  // The media query hook only rerenders at the md boundary; a resize inside the
  // desktop band, a software keyboard, or a taller body still has to pull the
  // panel back from the new edge.
  useEffect(() => {
    if (!isOpen || !enabled || !panelRef.current) return
    const panel = panelRef.current
    const clampToViewport = () => {
      const bounds = readPanelBounds(panel)
      if (!bounds) return
      setPosition((current) => {
        if (!current) return current
        const clamped = clampFloatingPosition(current.left, current.top, bounds.width, bounds.height)
        return clamped.left === current.left && clamped.top === current.top ? current : clamped
      })
    }
    window.addEventListener('resize', clampToViewport)
    window.visualViewport?.addEventListener('resize', clampToViewport)
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(clampToViewport)
    observer?.observe(panel)
    return () => {
      window.removeEventListener('resize', clampToViewport)
      window.visualViewport?.removeEventListener('resize', clampToViewport)
      observer?.disconnect()
    }
  }, [enabled, isOpen, overlayElement, panelRef])

  const handleDragStart = (event: React.PointerEvent<HTMLButtonElement>) => {
    if (!enabled || event.button !== 0) return
    const bounds = readPanelBounds(panelRef.current)
    if (!bounds) return
    dragStateRef.current = {
      pointerId: event.pointerId,
      offsetX: event.clientX - bounds.rect.left,
      offsetY: event.clientY - bounds.rect.top,
    }
    event.currentTarget.setPointerCapture?.(event.pointerId)
    // Keep the drag from starting a text selection or a synthetic form action.
    event.preventDefault()
    event.currentTarget.focus({ preventScroll: true })
    setPosition({ left: bounds.rect.left, top: bounds.rect.top })
    setIsDragging(true)
  }

  const handleDragMove = (event: React.PointerEvent<HTMLButtonElement>) => {
    const drag = dragStateRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    event.preventDefault()
    move(event.clientX - drag.offsetX, event.clientY - drag.offsetY)
    setHasMoved(true)
  }

  const handleDragEnd = (event: React.PointerEvent<HTMLButtonElement>) => {
    const drag = dragStateRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    dragStateRef.current = null
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId)
    }
    setIsDragging(false)
  }

  const reset = () => {
    setPosition(null)
    setHasMoved(false)
  }

  const handleHandleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>) => {
    if (!enabled) return
    if (event.key === 'Home') {
      event.preventDefault()
      reset()
      return
    }
    const step = event.shiftKey ? 40 : 12
    const deltas: Record<string, { left: number; top: number }> = {
      ArrowLeft: { left: -step, top: 0 },
      ArrowRight: { left: step, top: 0 },
      ArrowUp: { left: 0, top: -step },
      ArrowDown: { left: 0, top: step },
    }
    const delta = deltas[event.key]
    if (!delta) return
    const bounds = readPanelBounds(panelRef.current)
    if (!bounds) return
    const current = position ?? { left: bounds.rect.left, top: bounds.rect.top }
    event.preventDefault()
    move(current.left + delta.left, current.top + delta.top)
    setHasMoved(true)
  }

  return {
    position,
    hasMoved,
    isDragging,
    handleDragStart,
    handleDragMove,
    handleDragEnd,
    handleHandleKeyDown,
    reset,
  }
}
