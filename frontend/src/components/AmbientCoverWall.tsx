import { Link } from 'react-router-dom'
import type { CreatorShowcaseIssue } from '../services/api-creators'

export interface DisplayScene {
  key: string
  /** Creator detail route key; null for the unranked mixed fallback. */
  creatorKey: string | null
  title: string
  averageRating: number | null
  ratingsCount: number | null
  issues: (CreatorShowcaseIssue & { cover_url: string })[]
}

function formatAverage(value: number | null): string | null {
  if (value == null || Number.isNaN(value)) return null
  return value.toFixed(1)
}

export function SceneMeta({ scene }: { scene: DisplayScene }) {
  const avg = formatAverage(scene.averageRating)
  return (
    <div className="min-w-0">
      <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">
        {scene.creatorKey ? (
          <Link
            to={`/creators/${encodeURIComponent(scene.creatorKey)}`}
            className="rounded hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {scene.title}
          </Link>
        ) : (
          scene.title
        )}
      </p>
      <p className="mt-0.5 text-xs text-[var(--theme-text-muted)]">
        {avg ? `Avg ${avg}/5` : null}
        {avg && scene.ratingsCount != null ? ' · ' : null}
        {scene.ratingsCount != null ? `${scene.ratingsCount} rated` : null}
        {avg || scene.ratingsCount != null ? ' · ' : null}
        {scene.issues.length} {scene.issues.length === 1 ? 'cover' : 'covers'}
      </p>
    </div>
  )
}

export function Controls({
  isPlaying,
  isExplicitlyPaused,
  onPrev,
  onNext,
  onToggle,
  controlsId,
}: {
  isPlaying: boolean
  isExplicitlyPaused: boolean
  onPrev: () => void
  onNext: () => void
  onToggle: () => void
  controlsId: string
}) {
  const label = isExplicitlyPaused || !isPlaying ? 'Play slideshow' : 'Pause slideshow'
  return (
    <div className="flex items-center gap-2" role="group" aria-label="Showcase controls" id={controlsId}>
      <button
        type="button"
        onClick={onPrev}
        data-testid="showcase-prev"
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label="Previous creator"
      >
        Previous creator
      </button>
      <button
        type="button"
        onClick={onToggle}
        data-testid="showcase-toggle"
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label={label}
        aria-pressed={!isExplicitlyPaused}
      >
        <span className="inline-grid" aria-hidden="true">
          <span className={label === 'Pause slideshow' ? 'col-start-1 row-start-1' : 'invisible col-start-1 row-start-1'}>
            Pause slideshow
          </span>
          <span className={label === 'Play slideshow' ? 'col-start-1 row-start-1' : 'invisible col-start-1 row-start-1'}>
            Play slideshow
          </span>
        </span>
      </button>
      <button
        type="button"
        onClick={onNext}
        data-testid="showcase-next"
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label="Next creator"
      >
        Next creator
      </button>
    </div>
  )
}
