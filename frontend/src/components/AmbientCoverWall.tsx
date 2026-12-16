import type { FocusEvent, ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { ChevronLeftIcon, ChevronRightIcon, PauseIcon, PlayIcon } from '@heroicons/react/24/outline'
import ConnectedAmbientCoverCanvas from './ConnectedAmbientCoverCanvas'
import type { CreatorShowcaseIssue } from '../services/api-creators'
import type { AmbientCoverReference } from './AmbientCoverCanvas'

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

/** Exact issue identity and score for the Roll wall's accessible foreground. */
function wallIssueLabel(issue: CreatorShowcaseIssue): string {
  const base = `${issue.thread_title} #${issue.issue_number}`
  return issue.effective_rating == null ? `${base}, unrated` : `${base}, rated ${issue.effective_rating.toFixed(1)}`
}

/**
 * The Roll wall (#6870): one shared connected cover canvas fills the whole
 * idle workspace — including the space behind the die — while the compact
 * creator caption and slideshow controls stay foreground controls in the
 * stage's existing bottom band. The retired 2×2 banks enforced a 4+4
 * same-creator layout; the canvas is bounded and pool-driven instead.
 */
export function AmbientWall({
  scene,
  controls,
  ownerId,
  enabled,
  suspended,
  className,
  spotlight,
  announcement,
  isPlaying,
  onInteractionStart,
  onInteractionEnd,
  onFocus,
  onBlur,
}: {
  scene: DisplayScene | undefined
  controls: ReactNode
  ownerId: number
  enabled: boolean
  suspended: boolean
  className: string
  spotlight: AmbientCoverReference[]
  announcement: string | undefined
  isPlaying: boolean
  onInteractionStart: () => void
  onInteractionEnd: () => void
  onFocus: (event: FocusEvent<HTMLElement>) => void
  onBlur: (event: FocusEvent<HTMLElement>) => void
}) {
  return (
    <section
      className={`roll-showcase ${className}`}
      aria-label="Creator showcase"
      data-testid="creator-showcase-wall"
      onMouseEnter={onInteractionStart}
      onMouseLeave={onInteractionEnd}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      <ConnectedAmbientCoverCanvas
        ownerId={ownerId}
        enabled={enabled}
        suspended={suspended}
        spotlight={spotlight}
      />
      {scene ? (
        <>
          <div className="roll-showcase-foreground">
            <div className="roll-showcase-meta" data-testid="creator-showcase-meta">
              <SceneMeta scene={scene} />
            </div>
            {controls ? <div className="roll-showcase-controls">{controls}</div> : null}
          </div>
          <ul className="sr-only" data-testid="creator-showcase-issue-list">
            {scene.issues.map((issue) => (
              <li key={issue.issue_id}>{wallIssueLabel(issue)}</li>
            ))}
          </ul>
          {announcement ? (
            <p className="sr-only" aria-live={isPlaying ? 'off' : 'polite'}>
              Showing {announcement}
            </p>
          ) : null}
        </>
      ) : null}
    </section>
  )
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
        <ChevronLeftIcon className="h-5 w-5" aria-hidden="true" />
      </button>
      <button
        type="button"
        onClick={onToggle}
        data-testid="showcase-toggle"
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label={label}
        aria-pressed={!isExplicitlyPaused}
      >
        {isExplicitlyPaused || !isPlaying ? (
          <PlayIcon className="h-5 w-5" aria-hidden="true" />
        ) : (
          <PauseIcon className="h-5 w-5" aria-hidden="true" />
        )}
      </button>
      <button
        type="button"
        onClick={onNext}
        data-testid="showcase-next"
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label="Next creator"
      >
        <ChevronRightIcon className="h-5 w-5" aria-hidden="true" />
      </button>
    </div>
  )
}
