import { useEffect, useMemo, useState, type FocusEvent, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { ChevronLeftIcon, ChevronRightIcon, PauseIcon, PlayIcon } from '@heroicons/react/24/outline'
import ImageWithLoading from './ImageWithLoading'
import ConnectedAmbientCoverCanvas from './ConnectedAmbientCoverCanvas'
import { useCreatorShowcase } from '../hooks/useCreatorShowcase'
import { useShowcaseSlideshow } from '../hooks/useShowcaseSlideshow'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { matchesMediaQuery, subscribeMediaQuery } from '../utils/mediaQuery'
import type { CreatorShowcaseIssue, CreatorShowcaseResponse } from '../services/api-creators'
import type { AmbientCoverReference } from './AmbientCoverCanvas'

type GalleryVariant = 'strip' | 'mosaic' | 'wall'

interface AmbientCoverGalleryProps {
  variant: GalleryVariant
  /** Optional injected response for tests; when provided no query is issued. */
  showcase?: CreatorShowcaseResponse | null
  className?: string
  /** Issue the bounded showcase read only when this surface can render it. */
  enabled?: boolean
  /** Pause rotation without unmounting (e.g. Roll in progress or rating). */
  suspended?: boolean
  /** Authenticated reader whose ambient pool fills the wall (wall variant only). */
  ownerId?: number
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
/**
 * Covers one scene may prioritize on the Roll wall. The connected canvas fills
 * the rest of the wall from the reader's ambient pool, so this is a priority
 * bound, never a same-creator-only requirement (#6870).
 */
const WALL_SPOTLIGHT_LIMIT = 8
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

/** Exact issue identity and score for the Roll wall's accessible foreground. */
function wallIssueLabel(issue: CreatorShowcaseIssue): string {
  const base = `${issue.thread_title} #${issue.issue_number}`
  return issue.effective_rating == null ? `${base}, unrated` : `${base}, rated ${issue.effective_rating.toFixed(1)}`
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

/**
 * The Roll wall (#6870): one shared connected cover canvas fills the whole
 * idle workspace — including the space behind the die — while the compact
 * creator caption and slideshow controls stay foreground controls in the
 * stage's existing bottom band. The retired 2×2 banks enforced a 4+4
 * same-creator layout; the canvas is bounded and pool-driven instead.
 */
function AmbientWall({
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

export function AmbientCoverGallery({
  variant,
  showcase,
  className = '',
  enabled = true,
  suspended = false,
  ownerId = 0,
}: AmbientCoverGalleryProps) {
  const query = useCreatorShowcase(undefined, { enabled: enabled && showcase === undefined })
  const data = showcase !== undefined ? showcase : query.data
  const scenes = useMemo(() => pickScenes(data), [data])
  const isDesktop = useMediaMinWidth('(min-width: 768px)')
  const limit = isDesktop ? DESKTOP_LIMIT : MOBILE_LIMIT
  const stripLimit = isDesktop ? STRIP_DESKTOP_LIMIT : STRIP_MOBILE_LIMIT
  const sceneLimit =
    variant === 'wall' ? WALL_SPOTLIGHT_LIMIT : variant === 'strip' ? Math.min(limit, stripLimit) : limit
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
  const sceneKeys = useMemo(() => visibleScenes.map((scene) => scene.key), [visibleScenes])
  /** Current scene's covers, prioritized among the wall's tile references. */
  const spotlightRefs = useMemo<AmbientCoverReference[]>(
    () => (scene?.issues ?? []).map((issue) => ({ id: issue.issue_id, coverUrl: issue.cover_url })),
    [scene],
  )
  const paging = useMemo(
    () =>
      showcase !== undefined
        ? undefined
        : {
            hasMore: query.hasMore,
            isLoading: query.isLoading,
            isSinglePage: query.isSinglePage,
            exhibition: query.exhibition,
            loadMore: query.loadMore,
            restart: query.restart,
          },
    [showcase, query.hasMore, query.isLoading, query.isSinglePage, query.exhibition, query.loadMore, query.restart],
  )
  const slideshow = useShowcaseSlideshow({
    count: visibleScenes.length,
    suspended,
    keys: sceneKeys,
    paging,
  })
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

  const retryShowcase = () => {
    // A retry re-attempts the covers that failed and starts a fresh exhibition.
    setBrokenIds(new Set())
    slideshow.retry()
  }

  if (!enabled) {
    // Keep the controller mounted (and an explicit pause alive) without
    // rendering covers, so a hidden or unmeasured surface does no image work.
    return null
  }

  const sceneAnnouncement = (value: DisplayScene) =>
    value.creatorKey ? `${value.title}: ${issueLabel(value.issues[0])}.` : issueLabel(value.issues[0])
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
    // SAFETY: a FocusEvent's relatedTarget is the element gaining focus (a Node).
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
      slideshow.onInteractionEnd()
    }
  }

  const controls = scene && canNavigate ? (
    <Controls
      isPlaying={slideshow.isPlaying}
      isExplicitlyPaused={slideshow.isExplicitlyPaused}
      onPrev={slideshow.previous}
      onNext={slideshow.next}
      onToggle={slideshow.togglePlayPause}
      controlsId={`showcase-controls-${scene.key}`}
    />
  ) : null

  // The wall keeps painting the shared ambient canvas without a scene: the
  // reader's pool is the wall's source of truth, so a missing or failed
  // creator page only removes the foreground caption, never the background.
  if (variant === 'wall') {
    return (
      <AmbientWall
        scene={scene}
        controls={controls}
        ownerId={ownerId}
        enabled={enabled}
        suspended={suspended}
        className={className}
        spotlight={spotlightRefs}
        announcement={scene ? sceneAnnouncement(scene) : undefined}
        isPlaying={slideshow.isPlaying}
        onInteractionStart={slideshow.onInteractionStart}
        onInteractionEnd={slideshow.onInteractionEnd}
        onFocus={onFocus}
        onBlur={onBlur}
      />
    )
  }

  if (!scene) {
    // Every cover of the current page failed (or the page had nothing
    // renderable). The slideshow pages past it; once it is bounded out, or a
    // single-page exhibition has nothing left, offer a deliberate retry.
    const terminal =
      slideshow.stalled ||
      (paging !== undefined && scenes.length > 0 && !paging.isLoading && paging.isSinglePage)
    if (!terminal) return null
    return (
      <section
        className={`surface-panel rounded-2xl p-4 ${className}`}
        aria-label="Creator showcase"
        data-testid="creator-showcase-stalled"
      >
        <p className="text-sm text-[var(--theme-text-muted)]">Showcase covers aren’t loading right now.</p>
        <button
          type="button"
          onClick={retryShowcase}
          data-testid="showcase-retry"
          className="mt-3 inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] px-3 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Try again
        </button>
      </section>
    )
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

  if (variant === 'wall') {
    return (
      <section
        className={`roll-showcase ${className}`}
        aria-label="Creator showcase"
        data-testid="creator-showcase-wall"
        onMouseEnter={slideshow.onInteractionStart}
        onMouseLeave={slideshow.onInteractionEnd}
        onFocus={onFocus}
        onBlur={onBlur}
      >
        <ShowcaseBank issues={scene.issues.slice(0, WALL_BANK_SIZE)} side="left" onBroken={markBroken} />
        <ShowcaseBank issues={scene.issues.slice(WALL_BANK_SIZE, WALL_LIMIT)} side="right" onBroken={markBroken} />
        <div className="roll-showcase-meta" data-testid="creator-showcase-meta">
          <SceneMeta scene={scene} />
        </div>
        {controls ? <div className="roll-showcase-controls">{controls}</div> : null}
        <ul className="sr-only" data-testid="creator-showcase-issue-list">
          {scene.issues.map((issue) => (
            <li key={issue.issue_id}>{wallIssueLabel(issue)}</li>
          ))}
        </ul>
        <p className="sr-only" aria-live={slideshow.isPlaying ? 'off' : 'polite'}>
          Showing {announcement}
        </p>
      </section>
    )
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
