import { FreezeAmbientFade } from '../hooks/useAmbientRotation'
import { useContext, useMemo, useState } from 'react'
import { useCanvasSize } from '../hooks/useCanvasSize'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import './AmbientCoverCanvas.css'

export interface AmbientCoverReference {
  /** Stable identity for the reference (issue id, uuid, ...). */
  id: string | number
  /**
   * Provider cover URL as stored on the issue. Null or empty references are
   * dropped. The compact provider variant is requested, never the original.
   */
  coverUrl: string | null | undefined
}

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

/** Hard cap on visible tiles, regardless of container area. */
export const AMBIENT_CANVAS_MAX_TILES = 64
/** Portrait covers: height = width * TILE_ASPECT_RATIO. */
export const AMBIENT_CANVAS_TILE_ASPECT = 3 / 2
/** Tight gutter between tiles. */
export const AMBIENT_CANVAS_TILE_GAP = 6
/** Never shrink a tile below this width; the grid may clip instead. */
export const AMBIENT_CANVAS_MIN_TILE_WIDTH = 72

export interface AmbientGridPlan {
  columns: number
  rows: number
  tileWidth: number
  tileHeight: number
  gap: number
  /** Vertical offset that centers the (taller-than-canvas) grid; tiles bleed off both edges. */
  offsetY: number
  tileCount: number
}

/**
 * Plan a tightly spaced portrait-tile grid covering a width x height canvas.
 *
 * Tiles keep the 2:3 cover aspect ratio. The grid is exactly `width` wide,
 * tall enough to overflow the canvas symmetrically, and clipped by the
 * caller's `overflow: hidden`. The chosen column count is the largest that
 * keeps the tile count at or below {@link AMBIENT_CANVAS_MAX_TILES}, so small
 * canvases stay sparse and large canvases stay denser without ever exceeding
 * the cap. Returns null when the size is not a positive finite area.
 */
export function planAmbientGrid(width: number, height: number): AmbientGridPlan | null {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return null
  }
  const gap = AMBIENT_CANVAS_TILE_GAP
  const maxColumns = Math.max(1, Math.floor((width + gap) / (AMBIENT_CANVAS_MIN_TILE_WIDTH + gap)))
  let best: AmbientGridPlan | null = null
  for (let columns = 1; columns <= maxColumns; columns += 1) {
    // Fit the columns exactly across the canvas width so no horizontal
    // overflow escapes the frame; the vertical axis bleeds instead.
    const tileWidth = (width + gap) / columns - gap
    const tileHeight = tileWidth * AMBIENT_CANVAS_TILE_ASPECT
    const rows = Math.max(1, Math.ceil((height + gap) / (tileHeight + gap)))
    const tileCount = columns * rows
    if (tileCount > AMBIENT_CANVAS_MAX_TILES) continue
    best = {
      columns,
      rows,
      tileWidth,
      tileHeight,
      gap,
      offsetY: -(rows * tileHeight + (rows - 1) * gap - height) / 2,
      tileCount,
    }
  }
  if (!best) {
    // Degenerate aspect ratio (taller than ~64 portrait tiles in one column):
    // clamp to the tile cap instead of dropping the cover entirely.
    const rows = AMBIENT_CANVAS_MAX_TILES
    const tileHeight = (height + gap) / rows - gap
    const tileWidth = tileHeight / AMBIENT_CANVAS_TILE_ASPECT
    best = { columns: 1, rows, tileWidth, tileHeight, gap, offsetY: 0, tileCount: rows }
  }
  return best
}

interface ResolvedCover {
  id: string | number
  src: string
}

/**
 * Resolve references to distinct compact-variant URLs, preserving order.
 * Identical provider URLs collapse to one reference so the wall never shows
 * the same artwork twice while distinct covers remain unused.
 */
function resolveCovers(covers: AmbientCoverReference[]): ResolvedCover[] {
  const seen = new Set<string>()
  const resolved: ResolvedCover[] = []
  for (const reference of covers) {
    if (!reference) continue
    const src = reference.coverUrl ? coverUrlForDisplay(reference.coverUrl, 'compact') : null
    if (!src || seen.has(src)) continue
    seen.add(src)
    resolved.push({ id: reference.id, src })
  }
  return resolved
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
