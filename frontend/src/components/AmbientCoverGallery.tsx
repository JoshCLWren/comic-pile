import { useEffect, useMemo, useState, type FocusEvent } from 'react'
import { Link } from 'react-router-dom'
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

/**
 * One creator exhibit. A slideshow step is a whole creator scene: the creator
 * link, canonical average/rated count, ranked covers, issue labels and scores
 * all change together. The fallback is not a creator and never rotates.
 */
interface DisplayScene {
  key: string
  creatorKey: string | null
  title: string
  averageRating: number | null
  ratingsCount: number | null
  issues: ShowcaseIssueWithCover[]
}

interface DisplayScenes {
  creators: DisplayScene[]
  fallback: DisplayScene | null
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

function displayScenes(
  data: CreatorShowcaseResponse | null | undefined,
  brokenIds: ReadonlySet<number>,
  limit: number,
): DisplayScenes {
  if (!data) return { creators: [], fallback: null }
  const usable = (issue: CreatorShowcaseIssue): issue is ShowcaseIssueWithCover =>
    hasCover(issue) && !brokenIds.has(issue.issue_id)

  const creators: DisplayScene[] = []
  for (const scene of data.scenes) {
    const issues = scene.issues.filter(usable).slice(0, limit)
    if (issues.length === 0) continue
    creators.push({
      key: scene.canonical_creator_key,
      creatorKey: scene.canonical_creator_key,
      title: scene.display_name,
      averageRating: scene.average_rating,
      ratingsCount: scene.ratings_count,
      issues,
    })
  }
  if (creators.length > 0) return { creators, fallback: null }

  const fallbackIssues = data.fallback.issues.filter(usable).slice(0, limit)
  return {
    creators,
    fallback:
      fallbackIssues.length > 0
        ? {
            key: 'fallback',
            creatorKey: null,
            title: 'From your collection',
            averageRating: null,
            ratingsCount: null,
            issues: fallbackIssues,
          }
        : null,
  }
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
  const parts: string[] = []
  if (avg) parts.push(`Avg ${avg}/5`)
  if (scene.ratingsCount != null) parts.push(`${scene.ratingsCount} rated`)
  if (scene.creatorKey) {
    parts.push(`${total} ${total === 1 ? 'creator' : 'creators'}`)
    if (total > 1) parts.push(`${index + 1}/${total}`)
  } else {
    parts.push('Unranked')
  }
  return (
    <div className="min-w-0">
      <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">
        {scene.creatorKey ? (
          <Link
            to={`/creators/${encodeURIComponent(scene.creatorKey)}`}
            aria-label={`View creator ${scene.title}`}
            className="rounded-sm underline decoration-dotted underline-offset-2 hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {scene.title}
          </Link>
        ) : (
          scene.title
        )}
      </p>
      {parts.length > 0 ? (
        <p className="mt-0.5 text-xs text-[var(--theme-text-muted)]">{parts.join(' · ')}</p>
      ) : null}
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
        aria-label="Previous creator"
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
        aria-label="Next creator"
      >
        <ChevronRightIcon className="h-5 w-5" aria-hidden="true" />
      </button>
    </div>
  )
}

function IssueCard({
  issue,
  sizes,
  onBroken,
}: {
  issue: ShowcaseIssueWithCover
  sizes: string
  onBroken: (issueId: number) => void
}) {
  return (
    <figure className="min-w-0">
      <div className="aspect-[2/3] overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)]">
        <CoverImage issue={issue} sizes={sizes} className="h-full w-full object-cover" onBroken={onBroken} />
      </div>
      <figcaption className="mt-1 min-w-0">
        <p
          data-testid="showcase-issue-title"
          className="line-clamp-2 text-xs font-semibold text-[var(--theme-text-primary)]"
        >
          {issue.thread_title}
        </p>
        <p data-testid="showcase-issue-score" className="mt-0.5 text-[11px] text-[var(--theme-text-muted)]">
          #{issue.issue_number}
          {issue.effective_rating != null ? ` · ${issue.effective_rating.toFixed(1)}/5` : ''}
        </p>
      </figcaption>
    </figure>
  )
}

export function AmbientCoverGallery({ variant, showcase, className = '' }: AmbientCoverGalleryProps) {
  const query = useCreatorShowcase()
  const data = showcase !== undefined ? showcase : query.data
  const isDesktop = useMediaMinWidth('(min-width: 768px)')
  const limit = isDesktop ? DESKTOP_LIMIT : MOBILE_LIMIT
  const [brokenIds, setBrokenIds] = useState<Set<number>>(() => new Set())

  const scenes = useMemo(() => displayScenes(data, brokenIds, limit), [data, brokenIds, limit])
  const slideshow = useShowcaseSlideshow({ count: scenes.creators.length })
  const active: DisplayScene | null =
    scenes.creators[slideshow.index] ?? scenes.creators[0] ?? scenes.fallback
  const canRotate = scenes.creators.length > 1

  const markBroken = (issueId: number) => {
    setBrokenIds((prev) => {
      if (prev.has(issueId)) return prev
      const next = new Set(prev)
      next.add(issueId)
      return next
    })
  }

  if (!active) {
    return null
  }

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
  const controls = canRotate ? (
    <Controls
      isPlaying={slideshow.isPlaying}
      isExplicitlyPaused={slideshow.isExplicitlyPaused}
      onPrev={slideshow.previous}
      onNext={slideshow.next}
      onToggle={slideshow.togglePlayPause}
      controlsId={`showcase-controls-${active.key}`}
    />
  ) : null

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
          {active.issues.map((issue) => (
            <div
              key={issue.issue_id}
              className="aspect-[2/3] overflow-hidden rounded-md bg-[var(--theme-bg-hover)]"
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
          <SceneMeta scene={active} index={slideshow.index} total={scenes.creators.length} />
          {controls}
        </div>
        <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
          Showing {active.title}.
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
        <SceneMeta scene={active} index={slideshow.index} total={scenes.creators.length} />
        {controls}
      </div>

      <div className="mt-3 grid grid-cols-3 gap-2 sm:grid-cols-4 md:grid-cols-6">
        {active.issues.map((issue) => (
          <IssueCard
            key={issue.issue_id}
            issue={issue}
            sizes="(min-width: 768px) 120px, 28vw"
            onBroken={markBroken}
          />
        ))}
      </div>

      <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
        Showing {active.title}.
        {active.issues.length > 0 ? ` ${issueLabel(active.issues[0])}.` : ''}
      </p>
    </section>
  )
}

export default AmbientCoverGallery
