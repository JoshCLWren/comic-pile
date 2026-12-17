import { useId, type ComponentPropsWithoutRef, type ReactNode, type RefObject } from 'react'
import type { useFloatingPanelPosition } from './useFloatingPanelPosition'

type PanelSurfaceProps = ComponentPropsWithoutRef<'div'> & {
  panelRef: RefObject<HTMLDivElement | null>
  floating?: boolean
}

export default function FloatingPanelSurface({ panelRef, floating = false, className, ...props }: PanelSurfaceProps) {
  return <div {...props} ref={panelRef} className={floating ? `surface-floating flex flex-col overflow-hidden ${className ?? ''}` : className} />
}

export function PanelScrollBody({ compact = false, children }: { compact?: boolean; children: ReactNode }) {
  return <div className={compact
    ? 'overflow-y-auto space-y-3 min-h-0 px-4 md:px-5 pb-3.5 md:pb-4 overscroll-contain'
    : 'overflow-y-auto space-y-4 md:space-y-6 min-h-0 px-4 md:px-6 pb-4 md:pb-6 overscroll-contain'
  }>{children}</div>
}

export function FloatingPanelMoveControls({ motion, feedback = false, ariaLabel, resetAriaLabel }: {
  motion: ReturnType<typeof useFloatingPanelPosition>
  feedback?: boolean
  ariaLabel?: string
  resetAriaLabel?: string
}) {
  const moveHintId = useId()
  const {
    hasMoved: hasMovedPanel,
    isDragging: isDraggingPanel,
    handleDragStart,
    handleDragMove,
    handleDragEnd,
    handleHandleKeyDown,
    reset: resetFloatingPosition,
  } = motion
  const moveLabel = ariaLabel ?? (feedback ? 'Move feedback panel' : 'Move panel')
  const resetLabel = resetAriaLabel ?? (ariaLabel
    ? `${ariaLabel.replace(/^Move/, 'Reset')} position`
    : feedback ? 'Reset feedback panel position' : 'Reset panel position')
  return (
    <div className="hidden md:flex items-center gap-1">
      <button
        type="button"
        className={`inline-flex h-8 w-8 shrink-0 cursor-grab touch-none select-none items-center justify-center rounded-lg text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] active:cursor-grabbing ${isDraggingPanel ? 'cursor-grabbing bg-[var(--theme-bg-hover)]' : ''}`}
        aria-label={moveLabel}
        aria-describedby={moveHintId}
        title="Drag to move. Arrow keys reposition; Home resets."
        data-testid={feedback ? 'feedback-panel-handle' : 'floating-panel-handle'}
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
          aria-label={resetLabel}
        >
          Reset
        </button>
      )}
      <span id={moveHintId} className="sr-only">
        Drag the move handle to reposition the panel. With the handle focused, use the
        arrow keys to move it and Home to reset it.
      </span>
    </div>
  )
}
