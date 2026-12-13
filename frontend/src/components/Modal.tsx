import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import type { RefObject } from 'react'
import OverlayPortal from './OverlayPortal'
import { BREAKPOINTS, useMatchMedia } from '../utils/responsive'

interface ModalProps {
  isOpen: boolean
  title: string
  onClose: () => void
  children: React.ReactNode
  'data-testid'?: string
  /** Optional DOM id on the dialog panel, for an opener's `aria-controls`. */
  id?: string
  overlayClassName?: string
  autoFocus?: boolean
  size?: 'default' | 'large'
  /**
   * Dialog presentation. `drawer` keeps the phone bottom sheet below `md` and
   * docks the same panel to the right edge from `md` up (#6665). `floating`
   * keeps the page visible behind a movable inspection panel on desktop while
   * retaining the compact bottom sheet on phones (#6874).
   */
  presentation?: 'dialog' | 'drawer' | 'floating'
  /** Prevent Escape, backdrop and Close from dismissing an in-flight action. */
  closeDisabled?: boolean
  /** Stable focus target for completion paths that unmount the original trigger. */
  returnFocusRef?: RefObject<HTMLElement | null>
}

interface FloatingPosition {
  left: number
  top: number
}

interface DragState {
  pointerId: number
  offsetX: number
  offsetY: number
}

/** Keep a movable panel this far from every viewport edge. */
const FLOATING_MARGIN = 8

/** Bound a floating panel to the visible viewport, including a scaled mobile viewport. */
function clampFloatingPosition(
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

// Module-level lock counter so nested/overlapping modals don't prematurely
// unlock #root scroll. The lock is only released when the last modal closes.
let rootLockCount = 0
let savedOverflow = ''
let savedScrollTop = 0

// Module-level stack so overlapping modals know which one is on top. Each open
// also receives a higher visual layer, keeping Escape/backdrop ownership aligned
// with the modal the browser actually paints above the others.
const openModalStack: number[] = []
let nextModalId = 0
let nextModalLayer = 60

function isTopmostModal(modalId: number): boolean {
  return openModalStack[openModalStack.length - 1] === modalId
}

function getModalFocusableElements(modal: HTMLElement): HTMLElement[] {
  return Array.from(modal.querySelectorAll<HTMLElement>(
    'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
  )).filter(element => element.tabIndex >= 0 && !element.matches(':disabled, [hidden], [aria-hidden="true"]'))
}

function restoreModalFocus(
  returnFocusRef: RefObject<HTMLElement | null> | undefined,
  previousFocus: HTMLElement | null,
) {
  const returnTarget = returnFocusRef?.current
  if (returnTarget?.isConnected) {
    returnTarget.focus()
  } else if (previousFocus?.isConnected) {
    previousFocus.focus()
  }
}

export default function Modal({
  isOpen,
  title,
  onClose,
  children,
  'data-testid': testId,
  id,
  overlayClassName,
  autoFocus = true,
  size = 'default',
  presentation = 'dialog',
  closeDisabled = false,
  returnFocusRef,
}: ModalProps) {
  const [overlayElement, setOverlayElement] = useState<HTMLDivElement | null>(null)
  const modalRef = useRef<HTMLDivElement>(null)
  const closeButtonRef = useRef<HTMLButtonElement>(null)
  const previousFocusRef = useRef<HTMLElement | null>(null)
  const onCloseRef = useRef(onClose)
  const closeDisabledRef = useRef(closeDisabled)
  const titleId = useId()
  const moveHintId = useId()
  const isDrawer = presentation === 'drawer'
  const isFloating = presentation === 'floating'
  const isDesktop = useMatchMedia(`(min-width: ${BREAKPOINTS.md}px)`)
  const [floatingPosition, setFloatingPosition] = useState<FloatingPosition | null>(null)
  const [hasMovedPanel, setHasMovedPanel] = useState(false)
  const [isDraggingPanel, setIsDraggingPanel] = useState(false)
  const dragStateRef = useRef<DragState | null>(null)
  // A drawer keeps the phone bottom sheet and docks the same panel to the
  // right edge from `md` up. The two presentations own disjoint md+ classes so
  // no later utility silently overrides the other's height, radius or width.
  // The floating feedback presentation is a compact inspection surface: it is
  // translucent on purpose and never grows to a full-height sheet on phones.
  const panelClassName = isDrawer
    ? 'relative w-full h-[calc(100dvh-1rem)] max-h-[calc(100dvh-1rem)] md:h-full md:max-h-none md:max-w-md surface-modal flex flex-col overflow-hidden rounded-t-2xl md:rounded-none md:rounded-l-2xl animate-slide-up md:animate-fade-in pb-[env(safe-area-inset-bottom)]'
    : isFloating
      ? `relative w-full max-w-lg md:max-w-xl max-h-[min(88dvh,46rem)] md:max-h-[min(85vh,44rem)] surface-floating flex flex-col overflow-hidden rounded-t-2xl md:rounded-xl animate-slide-up md:animate-fade-in pb-[env(safe-area-inset-bottom)] md:absolute ${isDraggingPanel ? 'select-none' : ''}`
      : `relative w-full ${size === 'large' ? 'max-w-4xl' : 'max-w-lg'} h-[calc(100dvh-1rem)] md:h-auto surface-modal ${size === 'large' ? 'max-h-[calc(100dvh-1rem)] md:max-h-[90vh]' : 'max-h-[calc(100dvh-1rem)] md:max-h-[85vh]'} flex flex-col overflow-hidden rounded-t-2xl md:rounded-lg animate-slide-up md:animate-fade-in pb-[env(safe-area-inset-bottom)]`

  const modalIdRef = useRef<number | null>(null)
  if (modalIdRef.current === null) {
    modalIdRef.current = nextModalId++
  }

  // Keep onCloseRef up to date without causing effect re-runs
  useEffect(() => {
    onCloseRef.current = onClose
  })

  // Escape uses the latest pending state without re-registering the modal or
  // replacing the trigger whose focus must be restored on close.
  useLayoutEffect(() => {
    closeDisabledRef.current = closeDisabled
  })

  // OverlayPortal creates its shared root after the parent modal's first commit.
  // Wait until the portaled overlay node is attached before registering, layering,
  // or focusing the modal. This avoids dereferencing a ref that cannot exist yet.
  useLayoutEffect(() => {
    if (!isOpen || !overlayElement || !modalRef.current) return

    const modalId = modalIdRef.current!
    // This effect's cleanup always removes its entry before a rerun, so every
    // active modal has exactly one stack entry.
    openModalStack.push(modalId)
    overlayElement.style.zIndex = String(nextModalLayer++)

    // SAFETY: the modal is open here, so document.activeElement is a focusable DOM element that is an HTMLElement.
    previousFocusRef.current = document.activeElement as HTMLElement

    const modal = modalRef.current

    const handleKeyDown = (e: KeyboardEvent) => {
      if (!isTopmostModal(modalId)) return

      if (e.key === 'Escape') {
        if (!closeDisabledRef.current) onCloseRef.current()
        return
      }

      if (e.key === 'Tab') {
        // Async content can replace or enable controls after the dialog opens.
        // Recompute the boundaries so keyboard focus stays in the live dialog.
        const focusableElements = getModalFocusableElements(modal)
        const firstElement = focusableElements[0]
        const lastElement = focusableElements[focusableElements.length - 1]
        if (!firstElement) {
          e.preventDefault()
          modal.focus()
          return
        }
        const focusIsOnModal = document.activeElement === modal
        if (e.shiftKey) {
          if (focusIsOnModal || document.activeElement === firstElement) {
            e.preventDefault()
            lastElement?.focus()
          }
        } else if (focusIsOnModal || document.activeElement === lastElement) {
          e.preventDefault()
          firstElement?.focus()
        }
      }
    }

    document.addEventListener('keydown', handleKeyDown)

    // Focus the first input/textarea/select element, or fall back to the first focusable element
    const focusableArray = getModalFocusableElements(modal)
    const firstElement = focusableArray[0]
    const firstInput = focusableArray.find(
      el => el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT'
    )
    const targetElement = autoFocus
      ? firstInput || firstElement
      : closeButtonRef.current
    targetElement?.focus()

    return () => {
      document.removeEventListener('keydown', handleKeyDown)
      const cleanupIndex = openModalStack.indexOf(modalId)
      const wasTopmost = cleanupIndex === openModalStack.length - 1
      // An open modal always owns one stack entry until this cleanup executes.
      openModalStack.splice(cleanupIndex, 1)
      if (openModalStack.length === 0) nextModalLayer = 60

      // Only restore focus when this modal was the topmost layer. Closing a
      // lower modal must not steal focus from the modal rendered above it.
      if (wasTopmost) {
        restoreModalFocus(returnFocusRef, previousFocusRef.current)
      }
    }
  }, [autoFocus, isOpen, overlayElement, returnFocusRef])

  // A pending action can disable the currently focused control. Recompute the
  // live focus boundary after every render so focus never falls to document.body
  // and escapes the dialog while it remains open.
  useLayoutEffect(() => {
    if (!isOpen || !overlayElement || !isTopmostModal(modalIdRef.current!)) return
    const modal = modalRef.current
    const activeElement = document.activeElement
    if (
      modal
      && activeElement instanceof HTMLElement
      && modal.contains(activeElement)
      && !activeElement.matches(':disabled, [hidden], [aria-hidden="true"]')
    ) return
    if (!modal) return
    const focusTarget = getModalFocusableElements(modal)[0] ?? modal
    focusTarget.focus()
  })

  // Lock the #root scroller while a modal is open (fixes iOS scroll-bleed).
  // The dialog itself is portaled to document.body, so locking #root no longer
  // affects touch-panning inside modal content. The ref count still protects
  // nested and overlapping dialogs from prematurely restoring page scrolling.
  useEffect(() => {
    if (!isOpen) return
    const root = document.getElementById('root')
    if (!root) return
    if (rootLockCount === 0) {
      savedOverflow = root.style.overflow
      savedScrollTop = root.scrollTop
      root.style.overflow = 'hidden'
    }
    rootLockCount++
    return () => {
      rootLockCount--
      if (rootLockCount === 0) {
        root.style.overflow = savedOverflow
        root.scrollTop = savedScrollTop
      }
    }
  }, [isOpen])

  // A closed floating dialog reopens at its default place instead of carrying a
  // stale drag position into the next feedback session.
  useEffect(() => {
    if (isOpen) return
    setFloatingPosition(null)
    setHasMovedPanel(false)
    setIsDraggingPanel(false)
    dragStateRef.current = null
  }, [isOpen])

  // Place the panel on first open and keep it bounded when its content (an
  // error banner or the success receipt) changes height. Returning `current`
  // when the bounds already hold makes this a no-op instead of a render loop.
  useLayoutEffect(() => {
    if (!isOpen || !isFloating || !isDesktop || !modalRef.current) return
    const panel = modalRef.current
    const rect = panel.getBoundingClientRect()
    const width = rect.width || panel.offsetWidth
    const height = rect.height || panel.offsetHeight
    console.log('floating-layout', { isOpen, isFloating, isDesktop, rect: { left: rect.left, top: rect.top, width, height } })
    if (!width || !height) return
    setFloatingPosition((current) => {
      const base = current ?? { left: rect.left, top: rect.top }
      const clamped = clampFloatingPosition(base.left, base.top, width, height)
      return current && clamped.left === current.left && clamped.top === current.top
        ? current
        : clamped
    })
  }, [floatingPosition, isDesktop, isFloating, isOpen])

  // The media query hook only rerenders at the md boundary; a resize inside the
  // desktop band, a software keyboard, or a taller error/receipt body still has
  // to pull the panel back from the new edge.
  useEffect(() => {
    if (!isOpen || !isFloating || !isDesktop || !modalRef.current) return
    const panel = modalRef.current
    const clampToViewport = () => {
      const rect = panel.getBoundingClientRect()
      const width = rect.width || panel.offsetWidth
      const height = rect.height || panel.offsetHeight
      if (!width || !height) return
      setFloatingPosition((current) => {
        if (!current) return current
        const clamped = clampFloatingPosition(current.left, current.top, width, height)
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
  }, [isDesktop, isFloating, isOpen])

  const moveFloatingPanel = (left: number, top: number) => {
    const panel = modalRef.current
    if (!panel) return
    const rect = panel.getBoundingClientRect()
    const width = rect.width || panel.offsetWidth
    const height = rect.height || panel.offsetHeight
    if (!width || !height) return
    const next = clampFloatingPosition(left, top, width, height)
    setFloatingPosition((current) =>
      current && current.left === next.left && current.top === next.top ? current : next,
    )
  }

  const handleDragStart = (event: React.PointerEvent<HTMLButtonElement>) => {
    if (!isDesktop || event.button !== 0) return
    const panel = modalRef.current
    if (!panel) return
    const rect = panel.getBoundingClientRect()
    if (!rect.width || !rect.height) return
    dragStateRef.current = {
      pointerId: event.pointerId,
      offsetX: event.clientX - rect.left,
      offsetY: event.clientY - rect.top,
    }
    event.currentTarget.setPointerCapture?.(event.pointerId)
    // Keep the drag from starting a text selection or a synthetic form action.
    event.preventDefault()
    event.currentTarget.focus({ preventScroll: true })
    setFloatingPosition({ left: rect.left, top: rect.top })
    setIsDraggingPanel(true)
  }

  const handleDragMove = (event: React.PointerEvent<HTMLButtonElement>) => {
    const drag = dragStateRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    event.preventDefault()
    moveFloatingPanel(event.clientX - drag.offsetX, event.clientY - drag.offsetY)
    setHasMovedPanel(true)
  }

  const handleDragEnd = (event: React.PointerEvent<HTMLButtonElement>) => {
    const drag = dragStateRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    dragStateRef.current = null
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId)
    }
    setIsDraggingPanel(false)
  }

  const resetFloatingPosition = () => {
    setFloatingPosition(null)
    setHasMovedPanel(false)
  }

  const handleHandleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>) => {
    if (!isDesktop) return
    if (event.key === 'Home') {
      event.preventDefault()
      resetFloatingPosition()
      return
    }
    const panel = modalRef.current
    if (!panel) return
    const step = event.shiftKey ? 40 : 12
    const deltas: Record<string, { left: number; top: number }> = {
      ArrowLeft: { left: -step, top: 0 },
      ArrowRight: { left: step, top: 0 },
      ArrowUp: { left: 0, top: -step },
      ArrowDown: { left: 0, top: step },
    }
    const delta = deltas[event.key]
    if (!delta) return
    const rect = panel.getBoundingClientRect()
    const current = floatingPosition ?? { left: rect.left, top: rect.top }
    event.preventDefault()
    moveFloatingPanel(current.left + delta.left, current.top + delta.top)
    setHasMovedPanel(true)
  }

  if (!isOpen) return null

  return (
    <OverlayPortal layer="dialog">
      <div
        ref={setOverlayElement}
        className={`fixed inset-0 flex items-end justify-center p-4 pb-[max(1rem,env(safe-area-inset-bottom))] ${
          isDrawer
            ? 'md:items-stretch md:justify-end md:p-0'
            : isFloating
              ? 'md:items-start md:justify-center md:p-6'
              : 'md:items-center'
        } ${overlayClassName || ''}`}
        style={{ zIndex: 60 }}
      >
        <div
          className={
            isFloating
              ? 'absolute inset-0 bg-[var(--theme-bg-page)]/20 touch-none'
              : 'absolute inset-0 bg-[var(--theme-bg-page)]/60 surface-glass touch-none'
          }
          onClick={() => {
            if (!closeDisabled && isTopmostModal(modalIdRef.current!)) onClose()
          }}
          aria-hidden="true"
        ></div>
        <div
          ref={modalRef}
          id={id}
          data-testid={testId}
          tabIndex={-1}
          className={panelClassName}
          style={
            isFloating && isDesktop && floatingPosition
              ? { left: floatingPosition.left, top: floatingPosition.top }
              : undefined
          }
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
        >
          <div className="flex justify-center pt-2 pb-1 md:hidden shrink-0">
            <div className="w-10 h-1 bg-[var(--theme-border)] rounded-full" />
          </div>
          {/* Desktop keeps symmetric vertical padding so the close control never sits
              flush against the dialog's top edge (issue #3922). */}
          <div className="flex items-start justify-between gap-2 md:gap-4 px-4 md:px-6 pt-2 pb-3 md:py-4 shrink-0">
            {isFloating && (
              <div className="hidden md:flex items-center gap-1">
                <button
                  type="button"
                  className={`inline-flex h-8 w-8 shrink-0 cursor-grab touch-none select-none items-center justify-center rounded-lg text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] active:cursor-grabbing ${isDraggingPanel ? 'cursor-grabbing bg-[var(--theme-bg-hover)]' : ''}`}
                  aria-label="Move feedback panel"
                  aria-describedby={moveHintId}
                  title="Drag to move. Arrow keys reposition; Home resets."
                  data-testid="feedback-panel-handle"
                  onPointerDown={handleDragStart}
                  onPointerMove={handleDragMove}
                  onPointerUp={handleDragEnd}
                  onPointerCancel={handleDragEnd}
                  onKeyDown={handleHandleKeyDown}
                >
                  <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" className="h-4 w-4">
                    <circle cx="6" cy="4" r="1.2" />
                    <circle cx="10" cy="4" r="1.2" />
                    <circle cx="6" cy="8" r="1.2" />
                    <circle cx="10" cy="8" r="1.2" />
                    <circle cx="6" cy="12" r="1.2" />
                    <circle cx="10" cy="12" r="1.2" />
                  </svg>
                </button>
                {hasMovedPanel && (
                  <button
                    type="button"
                    onClick={resetFloatingPosition}
                    className="inline-flex h-8 items-center rounded-lg px-2 text-xs font-semibold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                    aria-label="Reset feedback panel position"
                  >
                    Reset
                  </button>
                )}
                <span id={moveHintId} className="sr-only">
                  Drag the move handle to reposition the panel. With the handle focused, use the
                  arrow keys to move it and Home to reset it.
                </span>
              </div>
            )}
            <h2 id={titleId} className="min-w-0 flex-1 text-base md:text-xl font-black tracking-tight text-[var(--theme-text-primary)]">{title}</h2>
            <button
              ref={closeButtonRef}
              type="button"
              onClick={onClose}
              disabled={closeDisabled}
              className="rounded text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors text-2xl leading-none py-1 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
              aria-label="Close modal"
            >
              &times;
            </button>
          </div>
          <div className="overflow-y-auto space-y-4 md:space-y-6 min-h-0 px-4 md:px-6 pb-4 md:pb-6 overscroll-contain">
            {children}
          </div>
        </div>
      </div>
    </OverlayPortal>
  )
}
