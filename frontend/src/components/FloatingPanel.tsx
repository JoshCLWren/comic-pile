import { useRef, useState } from 'react'
import OverlayPortal from './OverlayPortal'
import FloatingPanelSurface, { FloatingPanelMoveControls, PanelScrollBody } from './FloatingPanelSurface'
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
 * desktop it is absolutely positioned and viewport-clamped; on phones it
 * keeps a compact placement and scrolls internally.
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
  const panelMotion = useFloatingPanelPosition({
    isOpen,
    enabled: isDesktop,
    panelRef,
    overlayElement,
  })
  const { position: floatingPosition, isDragging: isDraggingPanel } = panelMotion

  const panelClassName = `relative w-full max-w-md max-h-[min(40dvh,calc(100dvh-var(--mobile-nav-height,4rem)-2rem-env(safe-area-inset-top)-env(safe-area-inset-bottom)))] md:max-h-[min(85dvh,44rem)] rounded-xl animate-slide-up md:animate-fade-in md:absolute ${isDraggingPanel ? 'select-none' : ''}`


  if (!isOpen) return null

  // The overlay root opts its direct children into pointer events, which
  // would let the full-viewport wrapper swallow clicks meant for the Roll
  // workspace behind the panel. Inline `none` on the wrapper and `auto` on
  // the panel keep only the panel interactive.
  const panelStyle: React.CSSProperties = { pointerEvents: 'auto' }
  if (isDesktop && floatingPosition) {
    panelStyle.left = floatingPosition.left
    panelStyle.top = floatingPosition.top
  }

  return (
    <OverlayPortal layer="dialog">
      <div
        ref={setOverlayElement}
        className={`fixed inset-0 z-50 flex items-end justify-center p-4 pb-[calc(var(--mobile-nav-height,4rem)+env(safe-area-inset-bottom)+1rem)] md:items-start md:justify-end md:p-6 ${overlayClassName || ''}`}
        style={{ pointerEvents: 'none' }}
      >
        <FloatingPanelSurface
          panelRef={panelRef}
          floating
          data-testid={testId}
          tabIndex={-1}
          className={panelClassName}
          style={panelStyle}
          role="region"
          aria-label={title}
        >
          <div className="flex items-center justify-between gap-2 md:gap-3 px-4 md:px-5 pt-2.5 pb-2 md:py-3 shrink-0">
            <FloatingPanelMoveControls motion={panelMotion} />
            <h2 className="min-w-0 flex-1 text-base md:text-lg font-black tracking-tight text-[var(--theme-text-primary)]">{title}</h2>
            <button
              type="button"
              onClick={onClose}
              className="rounded text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors text-2xl leading-none py-1 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              aria-label="Close panel"
            >
              &times;
            </button>
          </div>
          <PanelScrollBody compact>{children}</PanelScrollBody>
        </FloatingPanelSurface>
      </div>
    </OverlayPortal>
  )
}
