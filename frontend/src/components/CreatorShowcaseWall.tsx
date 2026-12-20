import { useCallback, useEffect, useMemo, useRef, useState, type FocusEvent } from 'react'
import { Link } from 'react-router-dom'
import CreatorExhibitCanvas from './CreatorExhibitCanvas'
import { useCreatorShowcase } from '../hooks/useCreatorShowcase'
import { useShowcaseSlideshow } from '../hooks/useShowcaseSlideshow'
import type { CreatorShowcaseResponse } from '../services/api-creators'
import {
  buildCreatorExhibits,
  exhibitCovers,
  filterExhibitIssues,
  formatCreatorRoles,
  isExhibitEligible,
  type CreatorExhibit,
} from './creatorShowcase'

interface CreatorShowcaseWallProps {
  /** Optional injected response for tests; when provided no query is issued. */
  showcase?: CreatorShowcaseResponse | null
  className?: string
  /** Issue the bounded showcase read only when this surface can render it. */
  enabled?: boolean
  /** Pause rotation without unmounting (e.g. Roll in progress or rating). */
  suspended?: boolean
  /** Authenticated reader; changing it resets the wall and its staged art. */
  ownerId?: number
}

const WALL_INTERVAL_MS = 15000

function issueLabel(issue: CreatorExhibit['issues'][number]): string {
  const base = `${issue.thread_title} #${issue.issue_number}`
  if (issue.effective_rating == null) return base
  return `${base} (${issue.effective_rating.toFixed(1)})`
}

function wallIssueLabel(issue: CreatorExhibit['issues'][number]): string {
  const base = `${issue.thread_title} #${issue.issue_number}`
  return issue.effective_rating == null
    ? `${base}, unrated`
    : `${base}, rated ${issue.effective_rating.toFixed(1)}`
}

function CreatorSceneMeta({ exhibit }: { exhibit: CreatorExhibit }) {
  const avg =
    exhibit.averageRating != null && !Number.isNaN(exhibit.averageRating)
      ? exhibit.averageRating.toFixed(1)
      : null
  const roles = formatCreatorRoles(exhibit.roles)
  return (
    <div className="min-w-0">
      <p className="truncate text-sm font-semibold text-[var(--theme-text-primary)]">
        <Link
          to={`/creators/${encodeURIComponent(exhibit.creatorKey)}`}
          className="rounded hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          {exhibit.title}
        </Link>
        {roles ? (
          <span className="font-normal text-[var(--theme-text-muted)]"> · {roles}</span>
        ) : null}
      </p>
      <p className="mt-0.5 text-xs text-[var(--theme-text-muted)]">
        {avg ? `Avg ${avg}/5` : null}
        {avg ? ' · ' : null}
        {exhibit.ratingsCount} rated comics
      </p>
      <p className="mt-0.5 text-[11px] text-[var(--theme-text-dim)]">
        Your ratings of these comics
      </p>
    </div>
  )
}

function useDocumentHidden(): boolean {
  const [hidden, setHidden] = useState(() => document.visibilityState === 'hidden')
  useEffect(() => {
    const update = () => setHidden(document.visibilityState === 'hidden')
    update()
    document.addEventListener('visibilitychange', update)
    return () => document.removeEventListener('visibilitychange', update)
  }, [])
  return hidden
}

/**
 * Roll's synchronized one-creator retrospective (#7225).
 *
 * One slideshow state drives both the full-bleed creator-only wall and its
 * caption. The next scene is staged off-opacity until every planned tile has
 * decoded, then the wall and caption commit together. Failed covers backfill
 * from unused same-creator art; a scene below six usable covers is skipped.
 * The generic ambient pool is never requested or merged here.
 */
export function CreatorShowcaseWall(props: CreatorShowcaseWallProps) {
  return <CreatorShowcaseWallInner key={props.ownerId ?? 0} {...props} />
}

function CreatorShowcaseWallInner({
  showcase,
  className = '',
  enabled = true,
  suspended = false,
}: CreatorShowcaseWallProps) {
  const query = useCreatorShowcase(undefined, { enabled: enabled && showcase === undefined })
  const data = showcase !== undefined ? showcase : query.data
  const exhibits = useMemo(() => buildCreatorExhibits(data), [data])
  const [brokenByScene, setBrokenByScene] = useState<Record<string, Set<string>>>({})
  const hidden = useDocumentHidden()

  const markBroken = useCallback((sceneKey: string, src: string) => {
    setBrokenByScene((previous) => {
      if (previous[sceneKey]?.has(src)) return previous
      const next = new Set(previous[sceneKey] ?? [])
      next.add(src)
      return { ...previous, [sceneKey]: next }
    })
  }, [])

  const eligible = useMemo(
    () =>
      exhibits
        .map((exhibit) => ({
          ...exhibit,
          issues: filterExhibitIssues(exhibit, brokenByScene[exhibit.key]),
        }))
        .filter((exhibit) => isExhibitEligible(exhibit.issues)),
    [exhibits, brokenByScene],
  )
  const sceneKeys = useMemo(() => eligible.map((exhibit) => exhibit.key), [eligible])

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
    [
      showcase,
      query.hasMore,
      query.isLoading,
      query.isSinglePage,
      query.exhibition,
      query.loadMore,
      query.restart,
    ],
  )

  const [committed, setCommitted] = useState<{ key: string; signature: string } | null>(null)
  const committedExhibit = committed
    ? eligible.find(
        (exhibit) => exhibit.key === committed.key && exhibit.signature === committed.signature,
      )
    : undefined

  useEffect(() => {
    if (committed && !committedExhibit) setCommitted(null)
  }, [committed, committedExhibit])

  const committedKey = committedExhibit
    ? `${committedExhibit.key}:${committedExhibit.signature}`
    : undefined
  // A staged scene pauses only the automatic timer; controls keep their state.
  const [holdAutoAdvance, setHoldAutoAdvance] = useState(false)
  const activeSlideshow = useShowcaseSlideshow({
    count: eligible.length,
    intervalMs: WALL_INTERVAL_MS,
    suspended,
    keys: sceneKeys,
    paging,
    commitKey: committedKey,
    holdAutoAdvance,
  })

  const target = eligible[activeSlideshow.index] ?? eligible[0]
  const staging =
    !hidden &&
    !suspended &&
    target &&
    (!committedExhibit ||
      committedExhibit.key !== target.key ||
      committedExhibit.signature !== target.signature)
      ? target
      : null
  useEffect(() => {
    setHoldAutoAdvance(staging !== null)
  }, [staging])
  const stagingCovers = useMemo(
    () => (staging ? exhibitCovers(staging.issues) : []),
    [staging],
  )
  const stagingToken = staging
    ? `${staging.key}:${staging.signature}:${stagingCovers.map((cover) => cover.coverUrl).join('|')}`
    : null
  const stagingTokenRef = useRef<string | null>(null)
  stagingTokenRef.current = stagingToken
  const targetRef = useRef<CreatorExhibit | undefined>(undefined)
  targetRef.current = target

  const commitStaging = useCallback((token: string | null) => {
    if (token === null || stagingTokenRef.current !== token) return
    const current = targetRef.current
    if (!current) return
    setCommitted({ key: current.key, signature: current.signature })
  }, [])

  const committedCovers = useMemo(
    () => (committedExhibit ? exhibitCovers(committedExhibit.issues) : []),
    [committedExhibit],
  )
  const animate = activeSlideshow.isPlaying
  const canNavigate = eligible.length > 1 || (paging !== undefined && !paging.isSinglePage)
  // #7536: the approved Ready wireframe keeps prev/pause/next off screen. The
  // issue allows one clearly labelled browse control instead of that trio, so
  // this is the only control the wall renders.
  const browse =
    committedExhibit && canNavigate ? (
      <button
        type="button"
        onClick={activeSlideshow.next}
        data-testid="showcase-browse"
        className="inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        Browse the pool
      </button>
    ) : null

  const onFocus = (event: FocusEvent<HTMLElement>) => {
    const related = event.relatedTarget
    if (!(related instanceof Node) || !event.currentTarget.contains(related)) {
      activeSlideshow.onInteractionStart()
    }
  }
  const onBlur = (event: FocusEvent<HTMLElement>) => {
    const related = event.relatedTarget
    if (!(related instanceof Node) || !event.currentTarget.contains(related)) {
      activeSlideshow.onInteractionEnd()
    }
  }

  const announcement = committedExhibit
    ? `${committedExhibit.title}${
        formatCreatorRoles(committedExhibit.roles)
          ? ` · ${formatCreatorRoles(committedExhibit.roles)}`
          : ''
      }: ${issueLabel(committedExhibit.issues[0])}.`
    : undefined

  return (
    <section
      className={`roll-showcase ${className}`}
      aria-label="Creator showcase"
      data-testid="creator-showcase-wall"
      onMouseEnter={activeSlideshow.onInteractionStart}
      onMouseLeave={activeSlideshow.onInteractionEnd}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      {committedExhibit ? (
        <CreatorExhibitCanvas
          key={`committed:${committedExhibit.key}:${committedExhibit.signature}`}
          covers={committedCovers}
          className={animate ? 'creator-exhibit-enter' : undefined}
          onCoverError={(src) => {
            if (committedExhibit) markBroken(committedExhibit.key, src)
          }}
        />
      ) : null}
      {staging && stagingCovers.length >= 6 ? (
        <CreatorExhibitCanvas
          key={`staging:${staging.key}:${staging.signature}`}
          covers={stagingCovers}
          testId="creator-exhibit-staging"
          tileTestId="creator-exhibit-staging-tile"
          className="creator-exhibit-staging"
          onCoverError={(src) => {
            if (staging) markBroken(staging.key, src)
          }}
          onReady={() => commitStaging(stagingToken)}
        />
      ) : null}
      {committedExhibit ? (
        <>
          <div className="roll-showcase-foreground">
            <div
              key={`meta:${committedExhibit.key}:${committedExhibit.signature}`}
              className={`roll-showcase-meta ${animate ? 'creator-exhibit-enter' : ''}`}
              data-testid="creator-showcase-meta"
            >
              <CreatorSceneMeta exhibit={committedExhibit} />
            </div>
            {browse ? <div className="roll-showcase-controls">{browse}</div> : null}
          </div>
          <ul className="sr-only" data-testid="creator-showcase-issue-list">
            {committedExhibit.issues.map((issue) => (
              <li key={issue.issue_id}>{wallIssueLabel(issue)}</li>
            ))}
          </ul>
          {announcement ? (
            <p className="sr-only" aria-live={activeSlideshow.isPlaying ? 'off' : 'polite'}>
              Showing {announcement}
            </p>
          ) : null}
        </>
      ) : null}
    </section>
  )
}

export default CreatorShowcaseWall
