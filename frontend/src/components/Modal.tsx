import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import type { RefObject } from 'react'
import OverlayPortal from './OverlayPortal'
import { useFloatingPanelPosition } from '../hooks/useFloatingPanelPosition'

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
   * (#6874) is a compact, translucent panel over a light, inert backdrop: a
   * short sheet below `md`, and from `md` up a corner panel the user can move by
   * its header or with the arrow keys so the screen underneath stays visible.
   */
  presentation?: 'dialog' | 'drawer' | 'floating'
  /** Prevent Escape, backdrop and Close from dismissing an in-flight action. */
  closeDisabled?: boolean
  /** Stable focus target for completion paths that unmount the original trigger. */
  returnFocusRef?: RefObject<HTMLElement | null>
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
  const isDrawer = presentation === 'drawer'
  const isFloating = presentation === 'floating'
  // Wait for the portal commit before subscribing to panel size changes.
  const floating = useFloatingPanelPosition(modalRef, isOpen && isFloating && overlayElement !== null)
  // A drawer keeps the phone bottom sheet and docks the same panel to the
  // right edge from `md` up. The two presentations own disjoint md+ classes so
  // no later utility silently overrides the other's height, radius or width.
  const panelClassName = isFloating
    ? 'relative w-full max-h-[min(70dvh,36rem)] md:max-w-sm md:max-h-[calc(100dvh-3rem)] surface-floating flex flex-col overflow-hidden rounded-t-2xl md:rounded-xl animate-slide-up md:animate-fade-in pb-[env(safe-area-inset-bottom)]'
    : isDrawer
    ? 'relative w-full h-[calc(100dvh-1rem)] max-h-[calc(100dvh-1rem)] md:h-full md:max-h-none md:max-w-md surface-modal flex flex-col overflow-hidden rounded-t-2xl md:rounded-none md:rounded-l-2xl animate-slide-up md:animate-fade-in pb-[env(safe-area-inset-bottom)]'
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

  if (!isOpen) return null

  return (
    <OverlayPortal layer="dialog">
      <div
        ref={setOverlayElement}
        className={`fixed inset-0 flex items-end justify-center p-4 pb-[max(1rem,env(safe-area-inset-bottom))] ${isFloating ? 'md:items-end md:justify-end md:p-6' : isDrawer ? 'md:items-stretch md:justify-end md:p-0' : 'md:items-center'} ${overlayClassName || ''}`}
        style={{ zIndex: 60 }}
      >
        {/* A floating panel's backdrop only keeps the page inert: it stays nearly
            clear so the reporter can read the screen, and a stray click on it
            does not throw the draft away (#6874). */}
        <div
          className={isFloating ? 'absolute inset-0 bg-[var(--theme-bg-page)]/10 touch-none' : 'absolute inset-0 bg-[var(--theme-bg-page)]/60 surface-glass touch-none'}
          onClick={() => {
            if (!isFloating && !closeDisabled && isTopmostModal(modalIdRef.current!)) onClose()
          }}
          aria-hidden="true"
        ></div>
        <div
          ref={modalRef}
          id={id}
          data-testid={testId}
          tabIndex={-1}
          className={panelClassName}
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          style={floating.style}
        >
          <div className="flex justify-center pt-2 pb-1 md:hidden shrink-0">
            <div className="w-10 h-1 bg-[var(--theme-border)] rounded-full" />
          </div>
          {/* Desktop keeps symmetric vertical padding so the close control never sits
              flush against the dialog's top edge (issue #3922). */}
          <div
            {...(floating.isMovable ? floating.handleProps : {})}
            data-testid={floating.isMovable ? 'modal-drag-handle' : undefined}
            className={`flex items-start justify-between gap-2 md:gap-4 px-4 md:px-6 pt-2 pb-3 md:py-4 shrink-0 ${floating.isMovable ? `select-none touch-none ${floating.isDragging ? 'cursor-grabbing' : 'cursor-grab'}` : ''}`}
          >
            {floating.isMovable && (
              <FloatingMoveControl onKeyDown={floating.onMoveKeyDown} />
            )}
            <h2 id={titleId} className="min-w-0 flex-1 text-base md:text-xl font-black tracking-tight text-[var(--theme-text-primary)]">{title}</h2>
            {floating.isMoved && (
              <button
                type="button"
                onClick={floating.reset}
                className="action-quiet shrink-0 rounded-lg px-2 py-1 text-xs font-semibold"
              >
                Reset position
              </button>
            )}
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

/**
 * Keyboard route for moving a floating panel: a focusable grip that takes the
 * arrow keys (Shift for bigger steps) and Home to put the panel back.
 */
function FloatingMoveControl({ onKeyDown }: { onKeyDown: (event: React.KeyboardEvent<HTMLElement>) => void }) {
  const hintId = useId()
  return (
    <>
      <button
        type="button"
        onKeyDown={onKeyDown}
        data-drag-grip=""
        aria-label="Move panel"
        aria-describedby={hintId}
        className="shrink-0 rounded px-1 text-lg leading-none text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        <span aria-hidden="true">⠿</span>
      </button>
      <span id={hintId} className="sr-only">
        Drag the header, or use the arrow keys, to move this panel. Hold Shift for bigger steps. Press Home to put it back.
      </span>
    </>
  )
}
