import { useEffect, useMemo, useState, type FocusEvent } from 'react'
import { ChevronLeftIcon, ChevronRightIcon, PauseIcon, PlayIcon } from '@heroicons/react/24/outline'
import ImageWithLoading from './ImageWithLoading'
import { useCreatorShowcase } from '../hooks/useCreatorShowcase'
import { useShowcaseSlideshow } from '../hooks/useShowcaseSlideshow'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { matchesMediaQuery, subscribeMediaQuery } from '../utils/mediaQuery'
import type { CreatorShowcaseIssue, CreatorShowcaseResponse } from '../services/api-creators'

type GalleryVariant = 'strip' | 'mosaic'

interface AmbientCoverGalleryProps {
  variant: GalleryVariant
  /** Optional injected response for tests; when provided no query is issued. */
  showcase?: CreatorShowcaseResponse | null
  className?: string
}

type ShowcaseIssueWithCover = CreatorShowcaseIssue & { cover_url: string }

interface DisplayScene {
  key: string
  title: string
  averageRating: number | null
  ratingsCount: number | null
  issues: ShowcaseIssueWithCover[]
}

const DESKTOP_LIMIT = 12
const MOBILE_LIMIT = 6

function useMediaMinWidth(query: string): boolean {
  const [matches, setMatches] = useState(() => matchesMediaQuery(query))
  useEffect(() => subscribeMediaQuery(query, setMatches), [query])
  return matches
}

function hasCover(issue: CreatorShowcaseIssue): issue is ShowcaseIssueWithCover {
  return (issue.cover_url ?? '').length > 0
}

function pickScene(data: CreatorShowcaseResponse | null | undefined): DisplayScene | null {
  if (!data) return null
  for (const scene of data.scenes) {
    const issues = scene.issues.filter(hasCover)
    if (issues.length > 0) {
      return {
        key: scene.canonical_creator_key,
        title: scene.display_name,
        averageRating: scene.average_rating,
        ratingsCount: scene.ratings_count,
        issues,
      }
    }
  }
  const fallbackIssues = data.fallback.issues.filter(hasCover)
  if (fallbackIssues.length > 0) {
    return {
      key: 'fallback',
      title: 'From your collection',
      averageRating: null,
      ratingsCount: null,
      issues: fallbackIssues,
    }
  }
  return null
}

function formatAverage(value: number | null): string | null {
  if (value == null || Number.isNaN(value)) return null
  return value.toFixed(1)
}

function issueLabel(issue: CreatorShowcaseIssue): string {
  const base = `${issue.thread_title} #${issue.issue_number}`
  if (issue.effective_rating == null) return base
  return `${base} (${issue.effective_rating.toFixed(1)})`
}

function CoverImage({
  issue,
  className,
  sizes,
  onBroken,
}: {
  issue: CreatorShowcaseIssue & { cover_url: string }
  className?: string
  sizes: string
  onBroken: (issueId: number) => void
}) {
  const src = coverUrlForDisplay(issue.cover_url, 'compact')
  if (!src) return null
  return (
    <ImageWithLoading
      src={src}
      alt=""
      loading="lazy"
      sizes={sizes}
      onError={() => onBroken(issue.issue_id)}
      className={className}
    />
  )
}

function SceneMeta({ scene, index, total }: { scene: DisplayScene; index: number; total: number }) {
  const avg = formatAverage(scene.averageRating)
  return (
    <div className="min-w-0">
      <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">{scene.title}</p>
      <p className="mt-0.5 text-xs text-[var(--theme-text-muted)]">
        {avg ? `Avg ${avg}/5` : null}
        {avg && scene.ratingsCount != null ? ' · ' : null}
        {scene.ratingsCount != null ? `${scene.ratingsCount} rated` : null}
        {(avg || scene.ratingsCount != null) ? ' · ' : null}
        {total} {total === 1 ? 'cover' : 'covers'}
        {total > 1 ? ` · ${index + 1}/${total}` : null}
      </p>
    </div>
  )
}

function Controls({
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
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label="Previous cover"
      >
        <ChevronLeftIcon className="h-5 w-5" aria-hidden="true" />
      </button>
      <button
        type="button"
        onClick={onToggle}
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
        className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        aria-label="Next cover"
      >
        <ChevronRightIcon className="h-5 w-5" aria-hidden="true" />
      </button>
    </div>
  )
}

export function AmbientCoverGallery({ variant, showcase, className = '' }: AmbientCoverGalleryProps) {
  const query = useCreatorShowcase()
  const data = showcase !== undefined ? showcase : query.data
  const scene = useMemo(() => pickScene(data), [data])
  const isDesktop = useMediaMinWidth('(min-width: 768px)')
  const limit = isDesktop ? DESKTOP_LIMIT : MOBILE_LIMIT
  const [brokenIds, setBrokenIds] = useState<Set<number>>(() => new Set())

  const visibleIssues = useMemo(
    () => (scene?.issues ?? []).filter((issue) => !brokenIds.has(issue.issue_id)).slice(0, limit),
    [scene, limit, brokenIds],
  )
  const slideshow = useShowcaseSlideshow({ count: visibleIssues.length })
  const markBroken = (issueId: number) => {
    setBrokenIds((prev) => {
      if (prev.has(issueId)) return prev
      const next = new Set(prev)
      next.add(issueId)
      return next
    })
  }

  if (!scene || visibleIssues.length === 0) {
    return null
  }

  const active = visibleIssues[slideshow.index] ?? visibleIssues[0]
  const onFocus = (event: FocusEvent<HTMLElement>) => {
    // React maps onFocus to focusin, which also fires for focus transfers
    // between descendants. Only count focus entering from outside so the
    // interaction counter stays balanced with the guarded blur handler.
    // SAFETY: a FocusEvent's relatedTarget is the element losing focus (a Node) or null.
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
      slideshow.onInteractionStart()
    }
  }
  const onBlur = (event: FocusEvent<HTMLElement>) => {
    // SAFETY: a FocusEvent's relatedTarget is the element gaining focus (a Node) or null.
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
      slideshow.onInteractionEnd()
    }
  }

  if (variant === 'mosaic') {
    return (
      <section
        className={`relative overflow-hidden rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] ${className}`}
        aria-label="Creator showcase"
        onMouseEnter={slideshow.onInteractionStart}
        onMouseLeave={slideshow.onInteractionEnd}
        onFocus={onFocus}
        onBlur={onBlur}
      >
        <div className="pointer-events-none grid grid-cols-4 gap-1 p-2 opacity-40 md:grid-cols-6" aria-hidden="true">
          {visibleIssues.map((issue, i) => (
            <div
              key={`${issue.issue_id}-${i}`}
              className={`aspect-[2/3] overflow-hidden rounded-md bg-[var(--theme-bg-hover)] ${i === slideshow.index ? 'ring-1 ring-[var(--theme-border)]' : ''}`}
            >
              <CoverImage
                issue={issue}
                sizes="(min-width: 768px) 10vw, 20vw"
                className="h-full w-full object-cover"
                onBroken={markBroken}
              />
            </div>
          ))}
        </div>
        <div className="relative flex flex-wrap items-end justify-between gap-3 border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)]/95 px-4 py-3">
          <SceneMeta scene={scene} index={slideshow.index} total={visibleIssues.length} />
          <Controls
            isPlaying={slideshow.isPlaying}
            isExplicitlyPaused={slideshow.isExplicitlyPaused}
            onPrev={slideshow.previous}
            onNext={slideshow.next}
            onToggle={slideshow.togglePlayPause}
            controlsId={`showcase-controls-${scene.key}`}
          />
        </div>
        <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
          Showing {issueLabel(active)}.
        </p>
      </section>
    )
  }

  return (
    <section
      className={`surface-panel rounded-2xl p-4 ${className}`}
      aria-label="Creator showcase"
      data-testid="creator-showcase-strip"
      onMouseEnter={slideshow.onInteractionStart}
      onMouseLeave={slideshow.onInteractionEnd}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <SceneMeta scene={scene} index={slideshow.index} total={visibleIssues.length} />
        <Controls
          isPlaying={slideshow.isPlaying}
          isExplicitlyPaused={slideshow.isExplicitlyPaused}
          onPrev={slideshow.previous}
          onNext={slideshow.next}
          onToggle={slideshow.togglePlayPause}
          controlsId={`showcase-controls-${scene.key}`}
        />
      </div>

      <div className="mt-3 overflow-hidden rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)]">
        <div className="relative aspect-[16/7] w-full max-h-56">
          {visibleIssues.map((issue, i) => (
            <div
              key={`${issue.issue_id}-${i}`}
              className="absolute inset-0 flex items-center justify-center p-3 transition-opacity duration-500 motion-reduce:transition-none"
              style={{ opacity: i === slideshow.index ? 1 : 0 }}
              aria-hidden={i === slideshow.index ? undefined : true}
            >
              <div className="flex h-full w-full max-w-md items-center gap-4">
                <div className="h-full aspect-[2/3] shrink-0 overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)]">
                  <CoverImage
                    issue={issue}
                    sizes="(min-width: 768px) 160px, 28vw"
                    className="h-full w-full object-cover pointer-events-none"
                    onBroken={markBroken}
                  />
                </div>
                <div className={`min-w-0 ${i === slideshow.index ? '' : 'invisible'}`}>
                  <p className="text-xs font-semibold uppercase tracking-wide text-[var(--theme-text-dim)]">
                    Showcase
                  </p>
                  <p
                    data-testid="showcase-issue-title"
                    className="mt-1 line-clamp-2 text-sm font-bold text-[var(--theme-text-primary)]"
                  >
                    {issue.thread_title}
                  </p>
                  <p data-testid="showcase-issue-score" className="mt-1 text-xs text-[var(--theme-text-muted)]">
                    Issue #{issue.issue_number}
                    {issue.effective_rating != null ? ` · Rated ${issue.effective_rating.toFixed(1)}` : ''}
                  </p>
                </div>
              </div>
            </div>
          ))}
        </div>
      </div>

      <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
        Showing {issueLabel(active)}.
      </p>
    </section>
  )
}

export default AmbientCoverGallery
