import { useId, type RefObject, useRef, useState, useEffect } from 'react'
import OverlayPortal from './OverlayPortal'
import FloatingPanelSurface, { FloatingPanelMoveControls, PanelScrollBody } from './FloatingPanelSurface'
import { useFloatingPanelPosition } from './useFloatingPanelPosition'
import { BREAKPOINTS, useMatchMedia } from '../utils/responsive'

interface LastReadFloatingSummaryProps {
  isOpen: boolean
  onClose: () => void
  children: React.ReactNode
  'data-testid'?: string
}

export default function LastReadFloatingSummary({
  isOpen,
  onClose,
  children,
  'data-testid': testId,
}: LastReadFloatingSummaryProps) {
  const [overlayElement, setOverlayElement] = useState<HTMLDivElement | null>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const isDesktop = useMatchMedia(`(min-width: ${BREAKPOINTS.md}px)`)
  const panelMotion = useFloatingPanelPosition({
    isOpen,
    enabled: isDesktop,
    panelRef: panelRef,
    overlayElement,
  })
  const { position: floatingPosition, isDragging: isDraggingPanel } = panelMotion

  if (!isOpen) return null

  return (
    <OverlayPortal layer="dialog">
      <div
        ref={setOverlayElement}
        className="fixed inset-0 pointer-events-none md:p-6"
        style={{ zIndex: 60 }}
      >
        <FloatingPanelSurface
          panelRef={panelRef}
          floating
          data-testid={testId}
          className={`pointer-events-auto relative w-full max-w-lg md:max-w-xl max-h-[min(88dvh,46rem)] md:max-h-[min(85vh,44rem)] rounded-t-2xl md:rounded-xl shadow-lg pb-[env(safe-area-inset-bottom)] md:absolute ${isDraggingPanel ? 'select-none' : ''}`}
          style={
            isDesktop && floatingPosition
              ? { left: floatingPosition.left, top: floatingPosition.top }
              : undefined
          }
        >
          <div className="flex justify-center pt-2 pb-1 md:hidden shrink-0">
            <div className="w-10 h-1 bg-[var(--theme-border)] rounded-full" />
          </div>
          <div className="flex items-center justify-between gap-2 md:gap-4 px-4 md:px-6 pt-2 pb-3 md:py-3 shrink-0">
            <FloatingPanelMoveControls motion={panelMotion} ariaLabel="Move last-read summary" />
            <button
              type="button"
              onClick={onClose}
              className="rounded text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors text-2xl leading-none py-1 md:ml-auto focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              aria-label="Dismiss last-read summary"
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
