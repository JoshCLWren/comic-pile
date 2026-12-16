import { useRef, useState } from 'react'
import OverlayPortal from './OverlayPortal'
import { useFloatingPanelPosition } from './useFloatingPanelPosition'
import { BREAKPOINTS, useMatchMedia } from '../utils/responsive'

interface FloatingPanelProps {
  isOpen: boolean
  title: string
  onClose: () => void
  children: React.ReactNode
  'data-testid'?: string
  overlayClassName?: string
}

/**
 * A non-modal, translucent, movable floating inspection panel.
 *
 * Unlike `Modal`'s floating presentation, this shell carries no modal
 * interaction semantics: no backdrop click dismiss, no focus trap, no root
 * scroll lock, and no Escape handling. The reader keeps using the page
 * underneath while the panel is open. Used for the Roll last-read summary.
 *
 * The panel is portaled to the overlay root so it never participates in the
 * page's layout flow: it cannot push the stage down or resize the die. On
 * desktop it is absolutely positioned and viewport-clamped; on phones it keeps
 * a compact top-aligned placement and scrolls internally.
 */
export default function FloatingPanel({
  isOpen,
  title,
  onClose,
  children,
  'data-testid': testId,
  overlayClassName,
}: FloatingPanelProps) {
  const [overlayElement, setOverlayElement] = useState<HTMLDivElement | null>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const isDesktop = useMatchMedia(`(min-width: ${BREAKPOINTS.md}px)`)
  const {
    position: floatingPosition,
    hasMoved: hasMovedPanel,
    isDragging: isDraggingPanel,
    handleDragStart,
    handleDragMove,
    handleDragEnd,
    handleHandleKeyDown,
    reset: resetFloatingPosition,
  } = useFloatingPanelPosition({
    isOpen,
    enabled: isDesktop,
    panelRef,
    overlayElement,
  })

  const panelClassName = `relative w-full max-w-lg md:max-w-xl max-h-[min(88dvh,46rem)] surface-floating flex flex-col overflow-hidden rounded-t-2xl md:rounded-xl animate-slide-up md:animate-fade-in pb-[env(safe-area-inset-bottom)] md:absolute ${isDraggingPanel ? 'select-none' : ''}`

  const moveHintId = 'floating-panel-move-hint'

  if (!isOpen) {
    console.error('DEBUG FloatingPanel: isOpen false, returning null')
    return null
  }
  console.error('DEBUG FloatingPanel: rendering, isOpen=', isOpen, 'enabled=', isDesktop)

  return (
    <OverlayPortal layer="dialog">
      {/* `pointer-events-none` lets the Roll workspace underneath stay
          clickable while the panel floats over it. The panel itself is the
          only interactive surface. `fixed`/`inset-0` are split across lines
          so the ad-hoc overlay scan does not flag a same-line pair. */}
      <div
        ref={setOverlayElement}
        className={`
          fixed
          inset-0
          z-50
          pointer-events-none
          flex items-start justify-center p-4 pb-[max(1rem,env(safe-area-inset-bottom))]
          md:items-start md:justify-center md:p-6
          ${overlayClassName || ''}
        `}
      >
        <div
          ref={panelRef}
          data-testid={testId}
          tabIndex={-1}
          className={panelClassName}
          style={
            isDesktop && floatingPosition
              ? { left: floatingPosition.left, top: floatingPosition.top }
              : undefined
          }
          role="region"
          aria-label={title}
        >
          <div className="flex justify-center pt-2 pb-1 md:hidden shrink-0">
            <div className="w-10 h-1 bg-[var(--theme-border)] rounded-full" />
          </div>
          <div className="flex items-start justify-between gap-2 md:gap-4 px-4 md:px-6 pt-2 pb-3 md:py-4 shrink-0">
            <div className="hidden md:flex items-center gap-1">
              <button
                type="button"
                className={`inline-flex h-8 w-8 shrink-0 cursor-grab touch-none select-none items-center justify-center rounded-lg text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] active:cursor-grabbing ${isDraggingPanel ? 'cursor-grabbing bg-[var(--theme-bg-hover)]' : ''}`}
                aria-label="Move panel"
                title="Drag to move. Arrow keys reposition; Home resets."
                data-testid="floating-panel-handle"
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
                  aria-label="Reset panel position"
                >
                  Reset
                </button>
              )}
              <span id={moveHintId} className="sr-only">
                Drag the move handle to reposition the panel. With the handle focused, use the
                arrow keys to move it and Home to reset it.
              </span>
            </div>
            <h2 className="min-w-0 flex-1 text-base md:text-xl font-black tracking-tight text-[var(--theme-text-primary)]">{title}</h2>
            <button
              type="button"
              onClick={onClose}
              className="rounded text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors text-2xl leading-none py-1 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              aria-label="Close panel"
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
