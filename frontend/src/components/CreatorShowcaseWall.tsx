import { useCallback, useEffect, useMemo, useRef, useState, type FocusEvent } from 'react'
import { useAmbientWall, useCreatorWall, type CreatorWallScene } from '../contexts/AmbientWallContext'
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
    <div
      className="min-w-0"
      role="group"
      aria-label={exhibit.title}
      data-testid="creator-showcase-meta"
    >
      <p
        className="surface-panel block w-fit max-w-full truncate px-1.5 py-1 text-[13px] leading-5 font-semibold tracking-tight text-[var(--theme-text-primary)] md:px-3 md:py-1.5 md:text-sm"
        data-testid="creator-showcase-credit"
      >
        {exhibit.title}
        {roles ? ` · ${roles}` : ''}
      </p>
      <p className="sr-only">
        {avg ? `Avg ${avg}/5 · ` : ''}
        {exhibit.ratingsCount} rated comics
      </p>
      <p className="sr-only">Your ratings of these comics</p>
    </div>
  )
}

/** One scene's identity on the wall: its creator and exact usable covers. */
function exhibitKey(exhibit: CreatorExhibit): string {
  return `${exhibit.key}:${exhibit.signature}`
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
 * One slideshow state drives the creator's covers on the shell wall and the
 * caption rendered here. This component paints no artwork of its own (#8014):
 * the shell shows the committed scene in place of the reader's cover pool, and
 * decodes the next one out of sight until wall and caption commit together.
 * Failed covers backfill from unused same-creator art; a scene below six usable
 * covers is skipped.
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
  const [showDefaultArt, setShowDefaultArt] = useState(false)
  const [pendingCreatorRestore, setPendingCreatorRestore] = useState(false)
  const committedExhibit = committed
    ? eligible.find(
        (exhibit) => exhibit.key === committed.key && exhibit.signature === committed.signature,
      )
    : undefined

  useEffect(() => {
    if (committed && !committedExhibit) setCommitted(null)
  }, [committed, committedExhibit])

  // Keep the slideshow's current scene pointing at the committed creator while
  // the creator wall is showing. A reader who browsed to another creator and
  // then returned to their own covers via "Show my covers" must not be
  // immediately overridden by a stale slideshow index left behind by browsing.
  useEffect(() => {
    if (!showDefaultArt && committedExhibit) {
      const at = eligible.indexOf(committedExhibit)
      if (at >= 0) activeSlideshow.setIndex(at)
    }
  }, [committedExhibit, showDefaultArt, eligible])

  useEffect(() => {
    if (pendingCreatorRestore && eligible.length === 0) {
      setPendingCreatorRestore(false)
      setShowDefaultArt(false)
    }
  }, [pendingCreatorRestore, eligible.length])

  const committedKey = committedExhibit ? exhibitKey(committedExhibit) : undefined
  const { paused } = useAmbientWall()
  // A staged scene or a paused wall stops only the automatic timer; controls
  // keep their state.
  const [holdAutoAdvance, setHoldAutoAdvance] = useState(false)
  const activeSlideshow = useShowcaseSlideshow({
    count: eligible.length,
    intervalMs: WALL_INTERVAL_MS,
    autoPage: false,
    suspended,
    keys: sceneKeys,
    paging,
    commitKey: committedKey,
    holdAutoAdvance: holdAutoAdvance || paused || showDefaultArt || pendingCreatorRestore,
  })

  const target = eligible[activeSlideshow.index] ?? eligible[0]
  const restoreTarget = committedExhibit ?? target
  const staging =
    !hidden &&
    !suspended &&
    (pendingCreatorRestore
      ? restoreTarget
      : showDefaultArt
        ? null
        : target &&
          (!committedExhibit ||
            committedExhibit.key !== target.key ||
            committedExhibit.signature !== target.signature)
          ? target
          : null)
  useEffect(() => {
    setHoldAutoAdvance(staging !== null)
  }, [staging])
  const stagingCovers = useMemo(
    () => (staging ? exhibitCovers(staging.issues) : []),
    [staging],
  )
  const stagingToken = staging
    ? `${exhibitKey(staging)}:${stagingCovers.map((cover) => cover.coverUrl).join('|')}`
    : null
  const stagingTokenRef = useRef<string | null>(null)
  stagingTokenRef.current = stagingToken
  const targetRef = useRef<CreatorExhibit | undefined>(undefined)
  targetRef.current = target
  const restoreTargetRef = useRef<CreatorExhibit | undefined>(undefined)
  restoreTargetRef.current = restoreTarget
  const pendingRestoreRef = useRef(false)
  pendingRestoreRef.current = pendingCreatorRestore

  const commitStaging = useCallback((token: string | null) => {
    if (token === null || stagingTokenRef.current !== token) return
    const current = pendingRestoreRef.current ? restoreTargetRef.current : targetRef.current
    if (!current) return
    setCommitted({ key: current.key, signature: current.signature })
    if (pendingRestoreRef.current) {
      setPendingCreatorRestore(false)
      setShowDefaultArt(false)
    }
  }, [])

  const committedCovers = useMemo(
    () => (committedExhibit ? exhibitCovers(committedExhibit.issues) : []),
    [committedExhibit],
  )
  const wallScene = useMemo<CreatorWallScene>(
    () =>
      showDefaultArt
        ? {
            art: null,
            next: staging
              ? {
                  key: exhibitKey(staging),
                  covers: stagingCovers,
                  onCoverError: (src) => markBroken(staging.key, src),
                  onReady: () => commitStaging(stagingToken),
                }
              : null,
          }
        : {
            art: committedExhibit
              ? {
                  key: exhibitKey(committedExhibit),
                  covers: committedCovers,
                  onCoverError: (src) => markBroken(committedExhibit.key, src),
                }
              : null,
            next: staging
              ? {
                  key: exhibitKey(staging),
                  covers: stagingCovers,
                  onCoverError: (src) => markBroken(staging.key, src),
                  onReady: () => commitStaging(stagingToken),
                }
              : null,
          },
    [showDefaultArt, committedExhibit, committedCovers, staging, stagingCovers, stagingToken, markBroken, commitStaging],
  )
  useCreatorWall(wallScene)
  const canNavigate = eligible.length > 1 || (paging !== undefined && !paging.isSinglePage)
  // #7536: the approved Ready wireframe keeps prev/pause/next off screen. The
  // issue allows one clearly labelled browse control instead of that trio, so
  // this is the only control the wall renders.
  const browse =
    committedExhibit && canNavigate && !showDefaultArt && !pendingCreatorRestore ? (
      <button
        type="button"
        onClick={activeSlideshow.next}
        data-testid="showcase-browse"
        className="inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] md:px-3"
      >
        Browse the pool
      </button>
    ) : null
  const defaultArtToggle =
    committedExhibit || ((showDefaultArt || pendingCreatorRestore) && eligible.length > 0) ? (
      <button
        type="button"
        disabled={suspended}
        aria-disabled={suspended || undefined}
        onClick={() => {
          if (suspended) return
          if (showDefaultArt || pendingCreatorRestore) {
            setPendingCreatorRestore(true)
            setShowDefaultArt(true)
          } else {
            setPendingCreatorRestore(false)
            setShowDefaultArt(true)
          }
        }}
        data-testid="showcase-default-art"
        aria-pressed={showDefaultArt || pendingCreatorRestore}
        className="inline-flex min-h-11 items-center justify-center rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2 text-sm text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:cursor-not-allowed disabled:opacity-60 md:px-3"
      >
        Show my covers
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

  const controls = browse || defaultArtToggle ? (
    <div className="roll-showcase-controls flex flex-row items-center gap-1 md:flex-row md:items-center md:gap-2">
      {[browse, defaultArtToggle].filter(Boolean)}
    </div>
  ) : null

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
      {committedExhibit && !showDefaultArt ? (
        <>
          <div className="roll-showcase-foreground">
            <CreatorSceneMeta exhibit={committedExhibit} />
            {controls}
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
      ) : showDefaultArt && eligible.length > 0 ? (
        <div className="roll-showcase-foreground">
          {controls}
        </div>
      ) : null}
    </section>
  )
}

export default CreatorShowcaseWall
