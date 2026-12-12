import ImageWithLoading, { WarmCoverImage } from '../../../components/ImageWithLoading'

interface RateCoverBackdropProps {
  /** Provider original; upgrades the warm cover once decoded. */
  originalUrl: string | null
  /** Already-loaded same-issue medium cover kept visible during decode. */
  warmUrl: string | null
  /** The original decoded and is fading in over the warm cover. */
  originalReady: boolean
  /** Suppress the spinner while good artwork already fills the surface. */
  showSpinner: boolean
  /** Opacity-only upgrade duration; 0 presents the original immediately. */
  transitionDurationMs: number
  onOriginalLoad: (img?: HTMLImageElement) => void
}

/**
 * The one Rate artwork rectangle (#6638). The warm medium cover and the
 * full-size original share these exact bounds and the 50% 38% crop, so the
 * upgrade is opacity-only and can never zoom, shift or blank the surface.
 */
export function RateCoverBackdrop({
  originalUrl,
  warmUrl,
  originalReady,
  showSpinner,
  transitionDurationMs,
  onOriginalLoad,
}: RateCoverBackdropProps) {
  return (
    <div className="roll-rate-backdrop" aria-hidden="true">
      <div className="roll-rate-art" data-testid="roll-rate-art">
        {originalUrl ? (
          <ImageWithLoading
            src={originalUrl}
            alt=""
            loading="eager"
            className="roll-rate-art-image"
            showSpinner={showSpinner}
            transitionDurationMs={transitionDurationMs}
            onLoad={onOriginalLoad}
          />
        ) : null}
        {warmUrl ? (
          <WarmCoverImage
            src={warmUrl}
            testId="roll-rate-warm-cover"
            className={`roll-rate-art-warm${originalReady ? ' roll-rate-art-warm-upgraded' : ''}`}
          />
        ) : null}
      </div>
      <div className="roll-rate-scrim" />
      {/* #6663: short phone-only top scrim behind the Back control #6671
          placed over this cover. Static, pointer-inert (the backdrop layer
          already is), and theme-token led; CSS hides it at `md` and up so
          desktop and the artwork bounds/crop never change. */}
      <div className="roll-rate-top-scrim" data-testid="roll-rate-top-scrim" />
    </div>
  )
}
