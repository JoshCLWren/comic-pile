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

interface DisplayScene {
  key: string
  /** Creator detail route key; null for the unranked mixed fallback. */
  creatorKey: string | null
  title: string
  averageRating: number | null
  ratingsCount: number | null
  issues: ShowcaseIssueWithCover[]
}

const DESKTOP_LIMIT = 12
const MOBILE_LIMIT = 6
/** The compact strip shows fewer covers than the background mosaic. */
const STRIP_DESKTOP_LIMIT = 6
const STRIP_MOBILE_LIMIT = 3

function useMediaMinWidth(query: string): boolean {
  const [matches, setMatches] = useState(() => matchesMediaQuery(query))
  useEffect(() => subscribeMediaQuery(query, setMatches), [query])
  return matches
}

function hasCover(issue: CreatorShowcaseIssue): issue is ShowcaseIssueWithCover {
  return (issue.cover_url ?? '').length > 0
}

/**
 * One exhibit per ranked creator scene. A slideshow step is a creator, never a
 * single highlighted issue. The unranked mixed fallback is not a creator: it is
 * only an exhibit when no creator scene has a usable cover.
 */
function pickScenes(data: CreatorShowcaseResponse | null | undefined): DisplayScene[] {
  if (!data) return []
  const scenes: DisplayScene[] = []
  for (const scene of data.scenes) {
    const issues = scene.issues.filter(hasCover)
    if (issues.length === 0) continue
    scenes.push({
      key: scene.canonical_creator_key,
      creatorKey: scene.canonical_creator_key,
      title: scene.display_name,
      averageRating: scene.average_rating,
      ratingsCount: scene.ratings_count,
      issues,
    })
  }
  if (scenes.length > 0) return scenes
  const fallbackIssues = data.fallback.issues.filter(hasCover)
  if (fallbackIssues.length === 0) return []
  return [
    {
      key: 'fallback',
      creatorKey: null,
      title: 'From your collection',
      averageRating: null,
      ratingsCount: null,
      issues: fallbackIssues,
    },
  ]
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
      // Ambient mosaics are decorative: they must never compete with the
      // primary issue artwork (Roll die, Rate cover, detail, visible Library
      // or Queue covers), which keeps the browser default priority.
      fetchPriority="low"
      sizes={sizes}
      onError={() => onBroken(issue.issue_id)}
      className={className}
    />
  )
}

function SceneMeta({ scene }: { scene: DisplayScene }) {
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

export function AmbientCoverGallery({ variant, showcase, className = '' }: AmbientCoverGalleryProps) {
  const query = useCreatorShowcase()
  const data = showcase !== undefined ? showcase : query.data
  const scenes = useMemo(() => pickScenes(data), [data])
  const isDesktop = useMediaMinWidth('(min-width: 768px)')
  const limit = isDesktop ? DESKTOP_LIMIT : MOBILE_LIMIT
  const stripLimit = isDesktop ? STRIP_DESKTOP_LIMIT : STRIP_MOBILE_LIMIT
  const sceneLimit = variant === 'strip' ? Math.min(limit, stripLimit) : limit
  const [brokenIds, setBrokenIds] = useState<Set<number>>(() => new Set())

  const visibleScenes = useMemo(
    () =>
      scenes
        .map((scene) => ({
          ...scene,
          issues: scene.issues.filter((issue) => !brokenIds.has(issue.issue_id)).slice(0, sceneLimit),
        }))
        .filter((scene) => scene.issues.length > 0),
    [scenes, sceneLimit, brokenIds],
  )
  const slideshow = useShowcaseSlideshow({ count: visibleScenes.length })
  const scene = visibleScenes[slideshow.index] ?? visibleScenes[0]
  const canNavigate = visibleScenes.length > 1

  const markBroken = (issueId: number) => {
    setBrokenIds((prev) => {
      if (prev.has(issueId)) return prev
      const next = new Set(prev)
      next.add(issueId)
      return next
    })
  }

  if (!scene) {
    return null
  }

  const announcement = scene.creatorKey
    ? `${scene.title}: ${issueLabel(scene.issues[0])}.`
    : issueLabel(scene.issues[0])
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

  const controls = canNavigate ? (
    <Controls
      isPlaying={slideshow.isPlaying}
      isExplicitlyPaused={slideshow.isExplicitlyPaused}
      onPrev={slideshow.previous}
      onNext={slideshow.next}
      onToggle={slideshow.togglePlayPause}
      controlsId={`showcase-controls-${scene.key}`}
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
        <div
          key={scene.key}
          className="animate-fade-in pointer-events-none grid grid-cols-4 gap-1 p-2 opacity-40 md:grid-cols-6"
          aria-hidden="true"
        >
          {scene.issues.map((issue) => (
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
          <SceneMeta scene={scene} />
          {controls}
        </div>
        <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
          Showing {announcement}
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
        <SceneMeta scene={scene} />
        {controls}
      </div>

      <div
        key={scene.key}
        className="animate-fade-in mt-3 overflow-hidden rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-page)] p-3"
      >
        <ul className="grid grid-cols-3 gap-3 sm:grid-cols-4 md:grid-cols-6">
          {scene.issues.map((issue) => (
            <li key={issue.issue_id} className="flex min-w-0 flex-col gap-1">
              <div className="aspect-[2/3] w-full overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)]">
                <CoverImage
                  issue={issue}
                  sizes="(min-width: 768px) 160px, 40vw"
                  className="pointer-events-none h-full w-full object-cover"
                  onBroken={markBroken}
                />
              </div>
              <p
                data-testid="showcase-issue-title"
                className="line-clamp-2 text-xs font-bold text-[var(--theme-text-primary)]"
              >
                {issue.thread_title}
              </p>
              <p data-testid="showcase-issue-score" className="text-[11px] text-[var(--theme-text-muted)]">
                Issue #{issue.issue_number}
                {issue.effective_rating != null ? ` · Rated ${issue.effective_rating.toFixed(1)}` : ''}
              </p>
            </li>
          ))}
        </ul>
      </div>

      <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
        Showing {announcement}
      </p>
    </section>
  )
}

export default AmbientCoverGallery
