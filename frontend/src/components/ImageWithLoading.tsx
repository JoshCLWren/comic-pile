import { useCallback, useEffect, useRef, useState } from 'react'
import LoadingSpinner from './LoadingSpinner'
import { safeCoverSrcSet } from '../utils/coverSrcSet'
import { isCoverImageWarm, isSafeCoverUrl, rememberLoadedCoverImage } from '../utils/coverImageSource'

export interface ImageSource {
  /** `srcset` for this source variant (e.g. a WebP or AVIF transform). */
  srcSet: string
  /** MIME type of the variant, e.g. `image/webp` or `image/avif`. */
  type: string
  /** Optional media condition for the source. */
  media?: string
  /** Optional sizes attribute for the source. */
  sizes?: string
}

interface ImageWithLoadingProps {
  /** Accessibility label for the image. Required so every caller makes an
   *  explicit decision: meaningful alt text, or `alt=""` for decorative. */
  alt: string
  src: string
  className?: string
  loading?: 'eager' | 'lazy'
  /**
   * Native fetch priority for this image. Leave unset for ordinary artwork
   * (the browser default); pass `low` for decorative ambient art so it never
   * competes with the primary issue cover, and reserve `high` for the actual
   * critical visible hero image.
   */
  fetchPriority?: 'high' | 'low' | 'auto'
  width?: number | string
  height?: number | string
  srcSet?: string
  sizes?: string
  /** Modern `<picture>` source variants (WebP/AVIF). Only used where the
   *  asset pipeline controls the source and can safely transform it. */
  sources?: ImageSource[]
  onError?: () => void
  placeholderClassName?: string
  onLoad?: (img: HTMLImageElement) => void
  /**
   * Render the loading spinner. Suppress it when the caller already paints
   * meaningful art (a warm cover) behind this image, so loading never replaces
   * good artwork with a spinner (issue #6638).
   */
  showSpinner?: boolean
  /** Opacity transition for the image itself; 0 upgrades instantly. */
  transitionDurationMs?: number
}

/**
 * Image component with loading state handling.
 *
 * Reserves the final image footprint with a single wrapper element and
 * overlays a loading treatment on top of it while the image loads, so the
 * loading indicator never adds extra layout space or shifts surrounding
 * content when the image arrives.
 *
 * ``placeholderClassName`` lets callers fill the reserved footprint with a
 * themed loading surface (for example ``animate-pulse``) so the loading state
 * occupies the same space as the final image instead of flashing a disjoint
 * background. ``onLoad`` reports the loaded image element so callers can react
 * to its intrinsic dimensions.
 *
 * Accessibility: ``alt`` is required. Pass a concise contextual label for
 * meaningful content images, or ``alt=""`` for genuinely decorative/redundant
 * images. There is no silent empty-alt default.
 *
 * Modern formats: pass ``sources`` (WebP/AVIF) to render a `<picture>` so the
 * browser selects the smallest supported variant without transforming the
 * source at runtime. Intrinsic ``width``/``height`` reserve the aspect ratio
 * up front to prevent image-driven CLS, and ``loading`` defaults to ``lazy``
 * (use ``eager`` only for the hero/LCP image).
 *
 * Network ownership belongs to the rendered `<img>`: the browser's native
 * lazy scheduler and the HTTP cache decide when an offscreen cover is fetched
 * (#6720). This component never starts a detached `Image` request on mount, so
 * ordinary rendering cannot compete with visible artwork or bypass lazy
 * loading. Deliberate bounded warm-ups (the Roll/Rate transition) call
 * ``preloadCoverImage`` directly at the transition that needs them.
 */
export default function ImageWithLoading(props: ImageWithLoadingProps) {
  // Stored cover URLs reach this single available `<img>` boundary; an unsafe
  // scheme (`file:`, `javascript:`, …) must never be emitted as a load. Render
  // the reserved footprint without an image so the caller's missing-art
  // treatment applies instead of a repeated blocked load on every render
  // (#7128). The reserved div carries the caller's intrinsic width/height and
  // themed placeholder surface so unsafe art holds the same footprint (and
  // loading surface) the loaded image would have occupied, with no layout
  // shift for surfaces that relied on the reservation.
  if (!isSafeCoverUrl(props.src)) {
    return (
      <div
        className={`relative ${props.placeholderClassName ?? ''} ${props.className ?? ''}`}
        style={
          props.width !== undefined || props.height !== undefined
            ? { width: props.width, height: props.height }
            : undefined
        }
        aria-hidden="true"
      />
    )
  }
  // A changed source selection owns a fresh element and loading lifecycle. This
  // prevents recycled Queue rows from painting prior art or accepting late events.
  const requestKey = JSON.stringify([props.src, props.srcSet, props.sizes, props.sources])
  const safeSources = props.sources
    ?.map((source) => ({ ...source, srcSet: safeCoverSrcSet(source.srcSet) ?? '' }))
    .filter((source) => source.srcSet !== '')
  return (
    <ImageRequest
      key={requestKey}
      {...props}
      srcSet={safeCoverSrcSet(props.srcSet)}
      sources={safeSources}
    />
  )
}

function ImageRequest({
  src,
  alt,
  className = '',
  loading = 'lazy',
  fetchPriority,
  width,
  height,
  srcSet,
  sizes,
  sources,
  onError,
  placeholderClassName,
  onLoad,
  showSpinner = true,
  transitionDurationMs = 300,
}: ImageWithLoadingProps) {
  // A revisit of an exact variant that already painted in this session starts
  // visible: no spinner and no opacity fade over art the reader has seen
  // (#6723). A different issue or provider variant is never warm.
  const [isLoaded, setIsLoaded] = useState(() => isCoverImageWarm(src))
  const [hasError, setHasError] = useState(false)
  const imgRef = useRef<HTMLImageElement | null>(null)
  const loadedRequestRef = useRef<string | null>(null)
  const failedRequestRef = useRef<string | null>(null)

  const requestOf = useCallback((img: HTMLImageElement) => img.currentSrc || img.src, [])

  const handleLoad = useCallback((img: HTMLImageElement) => {
    const request = requestOf(img)
    if (loadedRequestRef.current === request) return
    loadedRequestRef.current = request
    failedRequestRef.current = null
    // The exact URL just rendered successfully, so a later remount can start
    // warm without re-litigating spinner or fade.
    rememberLoadedCoverImage(request, img)
    setIsLoaded(true)
    setHasError(false)
    onLoad?.(img)
  }, [onLoad, requestOf])

  const handleError = useCallback((img: HTMLImageElement) => {
    const request = requestOf(img)
    if (failedRequestRef.current === request) return
    failedRequestRef.current = request
    setHasError(true)
    setIsLoaded(true)
    onError?.()
  }, [onError, requestOf])

  useEffect(() => {
    // A complete image with intrinsic dimensions is a cache-hit success. A lazy
    // image can be complete with zero width while deferred, so only a real error
    // event may settle that zero-width state as a failure.
    const img = imgRef.current
    if (img?.complete && img.naturalWidth > 0) {
      handleLoad(img)
    }
  }, [handleLoad])

  const imgProps = {
    src,
    alt,
    loading,
    fetchPriority,
    width,
    height,
    srcSet,
    sizes,
    className: `${className} transition-opacity duration-300 motion-reduce:transition-none ${isLoaded && !hasError ? 'opacity-100' : 'opacity-0'} ${hasError ? 'hidden' : ''}`,
    style: transitionDurationMs === 300 ? undefined : { transitionDuration: `${transitionDurationMs}ms` },
    onLoad: (event: React.SyntheticEvent<HTMLImageElement>) => {
      handleLoad(event.currentTarget)
    },
    onError: (event: React.SyntheticEvent<HTMLImageElement>) => {
      handleError(event.currentTarget)
    },
  }

  return (
    <div className={`relative ${className}`}>
      {!isLoaded && !hasError && showSpinner && (
        <div
          className={`absolute inset-0 flex items-center justify-center ${placeholderClassName ?? ''}`}
        >
          <LoadingSpinner size="sm" message="" />
        </div>
      )}
      {sources && sources.length > 0 ? (
        <picture>
          {sources.map((source, index) => (
            <source
              key={index}
              srcSet={source.srcSet}
              type={source.type}
              media={source.media}
              sizes={source.sizes}
            />
          ))}
          <img {...imgProps} ref={imgRef} />
        </picture>
      ) : (
        <img {...imgProps} ref={imgRef} />
      )}
    </div>
  )
}

/** Paint an already-loaded cover without restarting its loading lifecycle. */
export function WarmCoverImage({ src, className, testId }: {
  src: string
  className: string
  testId: string
}) {
  if (!isSafeCoverUrl(src)) {
    return <div aria-hidden="true" data-testid={testId} className={className} />
  }
  return <img src={src} alt="" draggable={false} data-testid={testId} className={className} />
}
