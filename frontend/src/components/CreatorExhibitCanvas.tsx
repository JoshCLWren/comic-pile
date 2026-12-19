import { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { FreezeAmbientFade } from '../hooks/useAmbientRotation'
import { useCanvasSize } from '../hooks/useCanvasSize'
import ImageWithLoading from './ImageWithLoading'
import { planCreatorExhibit, type AmbientCoverReference, type AmbientGridPlan } from './ambientCoverPlan'
import './AmbientCoverCanvas.css'

interface SettledTiles {
  key: string
  loaded: Set<string>
  failed: Set<string>
}

function carryOverSettled(
  previous: SettledTiles,
  planKey: string,
  planSrcs: ReadonlySet<string>,
): SettledTiles {
  if (previous.key === planKey) return previous
  const keep = (srcs: Set<string>) => new Set(Array.from(srcs).filter((src) => planSrcs.has(src)))
  return { key: planKey, loaded: keep(previous.loaded), failed: keep(previous.failed) }
}

interface CreatorExhibitCanvasProps {
  covers: AmbientCoverReference[]
  width?: number
  height?: number
  className?: string
  testId?: string
  tileTestId?: string
  onCoverError?: (src: string) => void
  /** Called once when every planned tile has decoded successfully. */
  onReady?: () => void
}

/**
 * Creator-only full-bleed cover wall (#7225). Uses the balanced pure grid from
 * #7222: all distinct covers before repeats, balanced repeats, no unrelated
 * filler, and an explicit empty state below six usable covers. Decorative,
 * pointer-inert and low priority so primary artwork always wins the network.
 */
export default function CreatorExhibitCanvas({
  covers,
  width: widthProp,
  height: heightProp,
  className,
  testId = 'ambient-cover-canvas',
  tileTestId = 'ambient-cover-tile',
  onCoverError,
  onReady,
}: CreatorExhibitCanvasProps) {
  const { rootRef, width, height } = useCanvasSize(widthProp, heightProp)
  const plan = useMemo(() => planCreatorExhibit(width, height, covers), [width, height, covers])
  const planKey = plan.state === 'ready' ? plan.tiles.map((tile) => tile.src).join('|') : ''
  const planSrcs = useMemo(
    () => new Set(plan.state === 'ready' ? plan.tiles.map((tile) => tile.src) : []),
    [plan],
  )
  const planKeyRef = useRef(planKey)
  planKeyRef.current = planKey
  const [settled, setSettled] = useState<SettledTiles>(() => ({
    key: '',
    loaded: new Set(),
    failed: new Set(),
  }))
  const current = useMemo(
    () => carryOverSettled(settled, planKey, planSrcs),
    [settled, planKey, planSrcs],
  )
  const { loaded, failed } = current
  const readyFiredRef = useRef<string | null>(null)
  const onReadyRef = useRef(onReady)
  onReadyRef.current = onReady
  const onCoverErrorRef = useRef(onCoverError)
  onCoverErrorRef.current = onCoverError
  const reportedErrorsRef = useRef<{ key: string; srcs: Set<string> }>({
    key: '',
    srcs: new Set<string>(),
  })

  useEffect(() => {
    if (reportedErrorsRef.current.key !== planKey) {
      reportedErrorsRef.current = { key: planKey, srcs: new Set<string>() }
    }
    readyFiredRef.current = null
  }, [planKey])

  const markLoaded = useCallback(
    (src: string) => {
      if (planKeyRef.current !== planKey) return
      setSettled((previous) => {
        const base = carryOverSettled(previous, planKey, planSrcs)
        if (base.loaded.has(src)) return base
        const nextLoaded = new Set(base.loaded)
        nextLoaded.add(src)
        return { key: planKey, loaded: nextLoaded, failed: base.failed }
      })
    },
    [planKey, planSrcs],
  )

  const markFailed = useCallback(
    (src: string) => {
      if (planKeyRef.current !== planKey) return
      setSettled((previous) => {
        const base = carryOverSettled(previous, planKey, planSrcs)
        if (base.failed.has(src)) return base
        const nextFailed = new Set(base.failed)
        nextFailed.add(src)
        return { key: planKey, loaded: base.loaded, failed: nextFailed }
      })
      if (reportedErrorsRef.current.key !== planKey) {
        reportedErrorsRef.current = { key: planKey, srcs: new Set<string>() }
      }
      if (reportedErrorsRef.current.srcs.has(src)) return
      reportedErrorsRef.current.srcs.add(src)
      onCoverErrorRef.current?.(src)
    },
    [planKey, planSrcs],
  )

  const artReady = useMemo(() => {
    if (plan.state !== 'ready' || !planKey || failed.size > 0) return false
    const unique = new Set(plan.tiles.map((tile) => tile.src))
    for (const src of unique) {
      if (!loaded.has(src)) return false
    }
    return true
  }, [plan, planKey, loaded, failed])

  useEffect(() => {
    if (!artReady || readyFiredRef.current === planKey) return
    readyFiredRef.current = planKey
    onReadyRef.current?.()
  }, [artReady, planKey])

  const state = plan.state === 'ready' ? 'ready' : 'empty'

  return (
    <div
      ref={rootRef}
      className={className ? `ambient-cover-canvas ${className}` : 'ambient-cover-canvas'}
      data-testid={testId}
      data-state={state}
      data-art-ready={artReady ? 'true' : 'false'}
      aria-hidden="true"
    >
      {plan.state === 'ready' ? (
        <>
          <div
            className="ambient-cover-canvas__grid"
            style={{
              gridTemplateColumns: `repeat(${plan.grid.columns}, ${plan.grid.tileWidth}px)`,
              gap: `${plan.grid.gap}px`,
              transform: `translateY(${plan.grid.offsetY}px)`,
            }}
          >
            {plan.tiles.map((tile, index) => (
              <div
                key={`${planKey}:${index}`}
                className="ambient-cover-canvas__tile"
                data-testid={tileTestId}
                style={{ width: plan.grid.tileWidth, height: plan.grid.tileHeight }}
              >
                <ExhibitTile
                  src={tile.src}
                  plan={plan.grid}
                  onLoaded={markLoaded}
                  onError={markFailed}
                />
              </div>
            ))}
          </div>
          <div className="ambient-cover-canvas__scrim" data-testid="ambient-cover-scrim" />
        </>
      ) : null}
    </div>
  )
}

function ExhibitTile({
  src,
  plan,
  onLoaded,
  onError,
}: {
  src: string
  plan: AmbientGridPlan
  onLoaded: (src: string) => void
  onError: (src: string) => void
}) {
  const [painted, setPainted] = useState<string | null>(null)
  const motion = useContext(FreezeAmbientFade)
  const [decoded, setDecoded] = useState<string | null>(null)
  const mountedRef = useRef(true)
  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
    }
  }, [])
  const layers = painted && painted !== src ? [painted, src] : [src]
  return layers.map((url) => (
    <div
      key={url}
      className="absolute inset-0"
      onAnimationEnd={(event) => {
        if (event.target === event.currentTarget && url === src) setPainted(url)
      }}
      style={{
        opacity: painted && painted !== url ? 0 : 1,
        animationName:
          painted && painted !== url && decoded === url ? 'ambient-tile-enter' : undefined,
        animationDuration: '600ms',
        animationTimingFunction: 'ease-out',
        animationFillMode: 'forwards',
        animationPlayState: motion === 'paused' ? 'paused' : 'running',
      }}
    >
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
        onError={() => onError(url)}
        onLoad={(image) => {
          if (painted === url) return
          const commit = () => {
            if (!mountedRef.current || !image.isConnected) return
            onLoaded(url)
            if (!painted || motion === 'still' || !image.animate) setPainted(url)
            else setDecoded(url)
          }
          if (image.decode) {
            void image.decode().then(commit, () => {
              if (mountedRef.current && image.isConnected) onError(url)
            })
          } else {
            commit()
          }
        }}
      />
    </div>
  ))
}

