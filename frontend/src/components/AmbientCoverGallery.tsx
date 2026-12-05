import { useEffect, useMemo, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { useAmbientScenes } from '../hooks/useAmbientScenes'
import { coverUrlForDisplay } from '../utils/coverImageSource'

type SceneIssue = {
  issue_id: number
  issue_number: string
  thread_id: number
  thread_title: string
  effective_rating: number | null
  cover_image_url: string
}

type Scene = {
  kind: 'creator' | 'collection' | string
  creator_key: string | null
  creator_name: string | null
  average_rating: number | null
  rated_count: number
  coverage_note: string | null
  issues: SceneIssue[]
}

interface Props {
  variant: 'strip' | 'background'
  className?: string
  /** When true (e.g. Roll selection/rating/animation), auto-rotation is paused. */
  suspendAutoAdvance?: boolean
  /** Limit rendered images (mobile can pass smaller). */
  maxImages?: number
}

const ROTATE_MS = 13_000

function usePrefersReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() => {
    if (typeof window === 'undefined') return false
    if (!window.matchMedia) return false
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches
  })
  useEffect(() => {
    if (typeof window === 'undefined') return
    if (!window.matchMedia) return
    const media = window.matchMedia('(prefers-reduced-motion: reduce)')
    const onChange = () => setReduced(media.matches)
    media.addEventListener?.('change', onChange)
    return () => media.removeEventListener?.('change', onChange)
  }, [])
  return reduced
}

export default function AmbientCoverGallery({
  variant,
  className = '',
  suspendAutoAdvance = false,
  maxImages = 6,
}: Props) {
  const { data, isError } = useAmbientScenes(true)
  const scenes = useMemo(() => {
    // SAFETY: ambient scene payload is untyped at the fetch boundary; cast to the local Scene shape before filtering.
    return (data?.scenes as Scene[] | undefined) ?? []
  }, [data?.scenes])
  const [index, setIndex] = useState(0)
  const [manualPaused, setManualPaused] = useState(false)
  const [hoverPaused, setHoverPaused] = useState(false)
  const [hiddenPaused, setHiddenPaused] = useState(() => (typeof document !== 'undefined' ? document.hidden : false))
  const reducedMotion = usePrefersReducedMotion()
  const rootRef = useRef<HTMLDivElement | null>(null)

  // Stable scene ordering for a mount; do not reshuffle on rerenders.
  const orderedScenes = useMemo(() => scenes.filter((s) => s.issues && s.issues.length > 0), [scenes])

  useEffect(() => {
    if (index >= orderedScenes.length) setIndex(0)
  }, [index, orderedScenes.length])

  useEffect(() => {
    const onVisibility = () => setHiddenPaused(document.hidden)
    document.addEventListener('visibilitychange', onVisibility)
    return () => document.removeEventListener('visibilitychange', onVisibility)
  }, [])

  const autoPaused = manualPaused || hoverPaused || hiddenPaused || suspendAutoAdvance || reducedMotion
  const canRotate = orderedScenes.length > 1

  useEffect(() => {
    if (!canRotate || autoPaused) return
    const id = window.setInterval(() => {
      setIndex((i) => (i + 1) % orderedScenes.length)
    }, ROTATE_MS)
    return () => window.clearInterval(id)
  }, [autoPaused, canRotate, orderedScenes.length])

  if (isError || orderedScenes.length === 0) return null

  const scene = orderedScenes[index % orderedScenes.length]
  const issues = scene.issues.slice(0, Math.max(1, maxImages))
  const isBackground = variant === 'background'

  const goPrev = () => setIndex((i) => (i - 1 + orderedScenes.length) % orderedScenes.length)
  const goNext = () => setIndex((i) => (i + 1) % orderedScenes.length)

  const controls = canRotate ? (
    <div className="flex items-center gap-1">
      <button
        type="button"
        aria-label="Previous cover scene"
        onClick={goPrev}
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        <svg viewBox="0 0 24 24" className="h-4 w-4" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><path d="m15 18-6-6 6-6"/></svg>
      </button>
      <button
        type="button"
        aria-label={manualPaused ? 'Play cover slideshow' : 'Pause cover slideshow'}
        aria-pressed={manualPaused}
        onClick={() => setManualPaused((p) => !p)}
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        {manualPaused ? (
          <svg viewBox="0 0 24 24" className="h-4 w-4" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z"/></svg>
        ) : (
          <svg viewBox="0 0 24 24" className="h-4 w-4" fill="currentColor" aria-hidden="true"><path d="M7 5h3v14H7zm7 0h3v14h-3z"/></svg>
        )}
      </button>
      <button
        type="button"
        aria-label="Next cover scene"
        onClick={goNext}
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        <svg viewBox="0 0 24 24" className="h-4 w-4" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><path d="m9 18 6-6-6-6"/></svg>
      </button>
    </div>
  ) : null

  const heading = scene.kind === 'creator' && scene.creator_name ? (
    <div className="min-w-0">
      <p className="text-[11px] font-semibold uppercase tracking-[0.12em] text-[var(--theme-text-dim)]">Top rated by creator</p>
      <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
        {scene.creator_key ? (
          <Link
            to={`/creators/${encodeURIComponent(scene.creator_key)}`}
            className="text-sm font-bold text-[var(--theme-text-primary)] underline decoration-dotted underline-offset-2 hover:text-[var(--theme-comic-accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] rounded-sm"
          >
            {scene.creator_name}
          </Link>
        ) : (
          <span className="text-sm font-bold text-[var(--theme-text-primary)]">{scene.creator_name}</span>
        )}
        {scene.average_rating != null && (
          <span className="text-xs text-[var(--theme-text-muted)]">
            Avg {scene.average_rating.toFixed(1)}/5 · {scene.rated_count} rated {scene.rated_count === 1 ? 'issue' : 'issues'}
          </span>
        )}
      </div>
      {scene.coverage_note ? (
        <p className="text-[11px] text-[var(--theme-text-dim)]">{scene.coverage_note}</p>
      ) : null}
    </div>
  ) : (
    <div className="min-w-0">
      <p className="text-[11px] font-semibold uppercase tracking-[0.12em] text-[var(--theme-text-dim)]">From your collection</p>
      <p className="text-sm font-bold text-[var(--theme-text-primary)]">A few covers from your library</p>
    </div>
  )

  return (
    <section
      ref={rootRef}
      aria-label="Collection cover gallery"
      className={isBackground ? `pointer-events-none ${className}` : `surface-panel rounded-xl border border-[var(--theme-border)] p-3 md:p-4 ${className}`}
      onMouseEnter={() => setHoverPaused(true)}
      onMouseLeave={() => setHoverPaused(false)}
      onFocusCapture={() => setHoverPaused(true)}
      onBlurCapture={(e) => {
        // SAFETY: FocusEvent.relatedTarget is typed as EventTarget | null; narrow to Node for contains().
        const next = e.relatedTarget as Node | null
        if (!rootRef.current?.contains(next)) setHoverPaused(false)
      }}
    >
      {!isBackground && (
        <div className="mb-3 flex items-start justify-between gap-3">
          {heading}
          {controls}
        </div>
      )}

      <div
        className={
          isBackground
            ? 'grid grid-cols-3 gap-2 opacity-20'
            : 'grid grid-cols-3 gap-2 sm:grid-cols-6'
        }
        aria-hidden={isBackground ? 'true' : undefined}
      >
        {issues.map((issue) => {
          const src = coverUrlForDisplay(issue.cover_image_url, isBackground ? 'compact' : 'compact')
          if (!src) return null
          const label = `${issue.thread_title} #${issue.issue_number}`
          return (
            <figure key={issue.issue_id} className="min-w-0">
              <div className="overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]">
                <img
                  src={src}
                  alt={isBackground ? '' : label}
                  loading="lazy"
                  decoding="async"
                  className="aspect-[2/3] w-full object-cover"
                  onError={(e) => {
                    // Omit broken covers quietly.
                    // SAFETY: closest() returns Element | null; cast to HTMLElement to call remove().
                    (e.currentTarget.closest('figure') as HTMLElement | null)?.remove()
                  }}
                />
              </div>
              {!isBackground && (
                <figcaption className="mt-1 min-w-0">
                  <p className="truncate text-[11px] font-medium text-[var(--theme-text-muted)]" title={label}>{label}</p>
                  {issue.effective_rating != null ? (
                    <p className="text-[11px] text-[var(--theme-text-dim)]">Rated {issue.effective_rating.toFixed(1)}</p>
                  ) : scene.kind !== 'creator' ? (
                    <p className="text-[11px] text-[var(--theme-text-dim)]">In your library</p>
                  ) : null}
                </figcaption>
              )}
            </figure>
          )
        })}
      </div>
    </section>
  )
}
