import { FreezeAmbientFade } from '../hooks/useAmbientRotation'
import { useContext, useMemo, useState } from 'react'
import { useCanvasSize } from '../hooks/useCanvasSize'
import ImageWithLoading from './ImageWithLoading'
import {
  planAmbientGrid,
  resolveCovers,
  type AmbientCoverReference,
  type AmbientGridPlan,
  type ResolvedCover,
} from './ambientCoverPlan'
import './AmbientCoverCanvas.css'

export {
  AMBIENT_CANVAS_MAX_TILES,
  AMBIENT_CANVAS_MIN_TILE_WIDTH,
  AMBIENT_CANVAS_TILE_ASPECT,
  AMBIENT_CANVAS_TILE_GAP,
  planAmbientGrid,
  type AmbientCoverReference,
  type AmbientGridPlan,
} from './ambientCoverPlan'

export interface AmbientCoverCanvasProps {
  /**
   * Cover references to tile. Order is preserved. Distinct references never
   * repeat until the pool is exhausted (then the cycle restarts), so supplying
   * at least as many references as the planned tile count guarantees every
   * visible tile is a different cover.
   */
  covers: AmbientCoverReference[]
  /**
   * Explicit container size in px. When omitted, the root measures itself
   * with a ResizeObserver and renders nothing until the first measurement.
   */
  width?: number
  height?: number
  className?: string
  onCoverError?: (src: string) => void
}

/**
 * Decorative, full-bleed tiled cover wall for ambient backgrounds.
 *
 * Presentational only: it fetches nothing and owns no navigation, slideshow or
 * page integration. The root is absolutely positioned (`inset: 0`), decorative
 * (`aria-hidden`) and pointer-inert, so it must sit inside a positioned
 * container behind real content. Empty or unresolved cover lists quietly fall
 * back to the theme page background. Tiles preserve the 2:3 cover aspect, the
 * visible tile count never exceeds {@link AMBIENT_CANVAS_MAX_TILES}, and each
 * image is lazy/low priority so primary artwork always wins the network.
 */
export default function AmbientCoverCanvas({
  covers,
  width: widthProp,
  height: heightProp,
  className,
  onCoverError,
}: AmbientCoverCanvasProps) {
  const { rootRef, width, height } = useCanvasSize(widthProp, heightProp)
  const resolved = useMemo(() => resolveCovers(covers), [covers])
  const plan = useMemo(() => planAmbientGrid(width, height), [width, height])

  const tiles = useMemo(() => {
    if (!plan || resolved.length === 0) return []
    const picked: ResolvedCover[] = []
    // Offset the cycle by one per row when the pool is shorter than the tile
    // count, so a short pool cannot stack the same artwork directly above or
    // below itself when its size divides the column count. With at least as
    // many distinct covers as tiles the plain cycle is kept, preserving the
    // guarantee that every visible tile is a different cover.
    const offsetPerRow = resolved.length < plan.tileCount
    for (let index = 0; index < plan.tileCount; index += 1) {
      const row = offsetPerRow ? Math.floor(index / plan.columns) : 0
      picked.push(resolved[(index + row) % resolved.length])
    }
    return picked
  }, [plan, resolved])

  const state = tiles.length > 0 ? 'ready' : 'empty'

  return (
    <div
      ref={rootRef}
      className={className ? `ambient-cover-canvas ${className}` : 'ambient-cover-canvas'}
      data-testid="ambient-cover-canvas"
      data-state={state}
      aria-hidden="true"
    >
      {plan && tiles.length > 0 ? (
        <>
          <div
            className="ambient-cover-canvas__grid"
            style={{
              gridTemplateColumns: `repeat(${plan.columns}, ${plan.tileWidth}px)`,
              gap: `${plan.gap}px`,
              transform: `translateY(${plan.offsetY}px)`,
            }}
          >
            {tiles.map((tile, index) => (
              <div
                key={index}
                className="ambient-cover-canvas__tile"
                data-testid="ambient-cover-tile"
                style={{ width: plan.tileWidth, height: plan.tileHeight }}
              >
                <CoverTile src={tile.src} plan={plan} onError={onCoverError} />
              </div>
            ))}
          </div>
          <div className="ambient-cover-canvas__scrim" data-testid="ambient-cover-scrim" />
        </>
      ) : null}
    </div>
  )
}

// A slot, not a URL, owns the painted image. Leave it mounted until the
// replacement in the same slot decodes, including during resize/backfill.
function CoverTile({ src, plan, onError }: {
  src: string
  plan: AmbientGridPlan
  onError?: (src: string) => void
}) {
  const [painted, setPainted] = useState<string | null>(null)
  const motion = useContext(FreezeAmbientFade)
  const [decoded, setDecoded] = useState<string | null>(null)
  const layers = painted && painted !== src ? [painted, src] : [src]
  return layers.map(url => (
    <div key={url} className="absolute inset-0"
      onAnimationEnd={event => {
        if (event.target === event.currentTarget && url === src) setPainted(url)
      }}
      style={{
        opacity: painted && painted !== url ? 0 : 1,
        animationName: painted && painted !== url && decoded === url
          ? 'ambient-tile-enter' : undefined,
        animationDuration: '600ms',
        animationTimingFunction: 'ease-out',
        animationFillMode: 'forwards',
        animationPlayState: motion === 'paused' ? 'paused' : 'running',
      }}>
      <ImageWithLoading
        src={url}
        alt=""
        loading="lazy"
        fetchPriority="low"
        width={Math.round(plan.tileWidth)}
        height={Math.round(plan.tileHeight)}
        showSpinner={false}
        transitionDurationMs={0}
        className="ambient-cover-canvas__image"
        onError={() => onError?.(url)}
        onLoad={image => {
          if (painted === url) return
          const commit = () => {
            if (!image.isConnected) return
            if (!painted || motion === 'still' || !image.animate) setPainted(url)
            else setDecoded(url)
          }
          if (image.decode) {
            void image.decode().then(commit, () => {
              if (image.isConnected) onError?.(url)
            })
          } else commit()
        }}
      />
    </div>
  ))
}
