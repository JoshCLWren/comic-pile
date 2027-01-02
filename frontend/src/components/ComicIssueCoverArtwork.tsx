import type { ReactNode } from 'react'
import { useCoverRendition } from '../hooks/useCoverRendition'
import {
  ROLL_COVER_SIZE,
  coverUrlForDisplay,
  coverUrlForHeroFallback,
  type CoverDisplaySize,
} from '../utils/coverImageSource'
import ImageWithLoading from './ImageWithLoading'

/** Props for the source-scoped cover artwork state. */
interface ComicIssueCoverArtworkProps {
  coverImageUrl: string | null
  coverPending: boolean
  threadTitle: string
  issueNumber: string
  eager: boolean
  displaySize: CoverDisplaySize
  imageClassName: string
  altText?: string
  onImageLoad?: (img: HTMLImageElement, displayUrl: string) => void
  onImageError?: () => void
  placeholderTestId: string
  children?: ReactNode
}

/** One cover image with its pending and missing states. */
export function ComicIssueCoverArtwork({
  coverImageUrl,
  coverPending,
  threadTitle,
  issueNumber,
  eager,
  displaySize,
  imageClassName,
  altText,
  onImageLoad,
  onImageError,
  placeholderTestId,
  children,
}: ComicIssueCoverArtworkProps) {
  // A provider asset can lack its large rendition; retry that cover at the
  // medium size before treating it as missing.
  const { url: displayUrl, isLast, markFailed } = useCoverRendition(
    coverUrlForDisplay(coverImageUrl, displaySize),
    displaySize === ROLL_COVER_SIZE ? coverUrlForHeroFallback(coverImageUrl) : null,
  )
  const hasCover = displayUrl != null
  const issueLabel = issueNumber ? `${threadTitle} #${issueNumber}` : threadTitle

  return (
    <>
      {hasCover ? (
        <ImageWithLoading
          src={displayUrl}
          alt={altText ?? `Cover for ${issueLabel}`}
          loading={eager ? 'eager' : 'lazy'}
          className={imageClassName}
          onLoad={(img) => onImageLoad?.(img, displayUrl)}
          onError={() => {
            markFailed()
            if (isLast) onImageError?.()
          }}
        />
      ) : coverPending ? (
        <div className="h-full w-full" data-testid={placeholderTestId} aria-hidden="true" />
      ) : (
        <div
          className="flex h-full w-full flex-col items-center justify-center gap-1 p-1 text-center"
          data-testid={placeholderTestId}
          aria-label={`No cover for ${issueLabel}`}
        >
          <span className="text-xs text-[var(--theme-text-dim)]">
            No cover
          </span>
        </div>
      )}
      {hasCover && children}
    </>
  )
}
