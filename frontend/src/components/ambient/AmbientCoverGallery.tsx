import { useCallback, useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { useCreatorShowcase } from '../../hooks/useCreatorShowcase'
import { creatorRoutePath } from '../../utils/creatorKey'
import { coverUrlForDisplay } from '../../utils/coverImageSource'
import { BREAKPOINTS, useMatchMedia } from '../../utils/responsive'
import type { ShowcaseIssue, ShowcaseScene } from '../../services/api-creator-showcase'
import './ambientGallery.css'

/** Bounded, unattended cadence inside the owner's 12–15s window (#6267). */
const ROTATION_MS = 13_500

export interface AmbientCoverGalleryProps {
  /** Quiet background mosaic for unused space, or in-flow compact cover strip. */
  composition: 'background' | 'strip'
  /** Roll only uses genuinely unused wide side space; skips the read below xl. */
  wideOnly?: boolean
  /** Pause while Roll is animating, selecting or rating. */
  paused?: boolean
}

interface Rotation {
  index: number
  paused: boolean
  interacting: boolean
  next: () => void
  previous: () => void
  toggle: () => void
  pauseForInteraction: () => void
  resumeFromInteraction: () => void
}

/**
 * One client-side rotation owner shared by every composition. The scene list
 * comes from a single cached projection; nothing here reorders the library,
 * re-randomises on rerender, polls, or mutates reading state. An explicit
 * pause is never overridden by a later visibility or motion change.
 */
function useSceneRotation(sceneCount: number, blocked: boolean): Rotation {
  const prefersReducedMotion = useMatchMedia('(prefers-reduced-motion: reduce)')
  const [index, setIndex] = useState(0)
  const [explicitPause, setExplicitPause] = useState<boolean | null>(null)
  const [interacting, setInteracting] = useState(false)
  const [documentHidden, setDocumentHidden] = useState(false)
  const initialized = useRef(false)

  // Vary the opening scene between fresh visits without touching functional
  // Roll state or re-randomising on an unrelated rerender.
  useEffect(() => {
    if (initialized.current || sceneCount <= 1) return
    initialized.current = true
    setIndex(Math.floor(Date.now() / ROTATION_MS) % sceneCount)
  }, [sceneCount])

  useEffect(() => {
    const onVisibility = () => setDocumentHidden(document.hidden)
    onVisibility()
    document.addEventListener('visibilitychange', onVisibility)
    return () => document.removeEventListener('visibilitychange', onVisibility)
  }, [])

  const paused = explicitPause ?? prefersReducedMotion
  const active = sceneCount > 1 && !blocked && !paused && !interacting && !documentHidden

  useEffect(() => {
    if (!active) return
    const timer = window.setInterval(() => {
      setIndex((current) => (current + 1) % sceneCount)
    }, ROTATION_MS)
    return () => window.clearInterval(timer)
  }, [active, sceneCount])

  const step = useCallback(
    (direction: number) => {
      if (sceneCount === 0) return
      setIndex((current) => (current + direction + sceneCount) % sceneCount)
    },
    [sceneCount],
  )

  return {
    index,
    paused,
    interacting,
    next: () => step(1),
    previous: () => step(-1),
    toggle: () => setExplicitPause(!paused),
    pauseForInteraction: () => setInteracting(true),
    resumeFromInteraction: () => setInteracting(false),
  }
}

/** One decorative cover; a broken provider URL is omitted instead of left blank. */
function AmbientCover({ issue }: { issue: ShowcaseIssue }) {
  const [failed, setFailed] = useState(false)
  if (failed) return null
  return (
    <img
      className="ambient-gallery__cover"
      src={coverUrlForDisplay(issue.cover_image_url, 'compact') ?? issue.cover_image_url}
      alt=""
      loading="lazy"
      decoding="async"
      onError={() => setFailed(true)}
    />
  )
}

function SceneCaption({ scene }: { scene: ShowcaseScene }) {
  if (scene.kind === 'creator' && scene.creator_key && scene.creator_name) {
    return (
      <div className="ambient-gallery__caption" data-testid="ambient-scene-caption">
        <Link
          to={creatorRoutePath(scene.creator_key)}
          className="ambient-gallery__creator"
          data-testid="ambient-creator-link"
        >
          {scene.creator_name}
        </Link>
        <p className="ambient-gallery__summary">
          {scene.average_rating == null
            ? 'No personal average yet'
            : `${scene.average_rating.toFixed(1)} / 5 average`}
          <span aria-hidden="true"> · </span>
          {scene.rated_sample_count ?? 0} rated issues
          {scene.sample_is_partial ? ' (small sample)' : ''}
        </p>
        <ul className="ambient-gallery__issues">
          {scene.issues.map((issue) => (
            <li key={issue.issue_id}>
              <span className="ambient-gallery__issue-name">
                {issue.series_title} #{issue.issue_number}
              </span>
              {issue.rating != null ? (
                <span className="ambient-gallery__issue-rating">{issue.rating.toFixed(1)} / 5</span>
              ) : null}
            </li>
          ))}
        </ul>
      </div>
    )
  }
  return (
    <div className="ambient-gallery__caption" data-testid="ambient-scene-caption">
      <p className="ambient-gallery__creator">From your collection</p>
      <p className="ambient-gallery__summary">Stored covers, no rating shown</p>
      <ul className="ambient-gallery__issues">
        {scene.issues.map((issue) => (
          <li key={issue.issue_id}>
            <span className="ambient-gallery__issue-name">
              {issue.series_title} #{issue.issue_number}
            </span>
          </li>
        ))}
      </ul>
    </div>
  )
}

/**
 * Shared ambient presentation for sparse surfaces (#6267).
 *
 * Art is decorative and inert; creator identity, ratings and controls are
 * meaningful foreground content. A failed or empty sample renders nothing, so
 * the existing Night Shift surface remains intact.
 */
export function AmbientCoverGallery({
  composition,
  wideOnly = false,
  paused = false,
}: AmbientCoverGalleryProps) {
  const isWide = useMatchMedia(`(min-width: ${BREAKPOINTS.xl}px)`)
  const isMobile = useMatchMedia(`(max-width: ${BREAKPOINTS.md - 1}px)`)
  const enabled = !wideOnly || isWide
  const { data } = useCreatorShowcase(enabled)
  const scenes = data?.scenes ?? []
  const rotation = useSceneRotation(scenes.length, paused)
  const sceneIndex = scenes.length === 0 ? 0 : rotation.index % scenes.length
  const scene = scenes[sceneIndex]
  // Fewer rendered images on phones; the unmounted wide surface does no image
  // work at all. The art is lazy-loaded and never prefetched by this component.
  const displayedIssues = isMobile ? scene?.issues.slice(0, 3) ?? [] : scene?.issues ?? []
  const galleryRef = useRef<HTMLElement>(null)
  const isWithinGallery = (target: EventTarget | null) =>
    target instanceof Node && galleryRef.current?.contains(target) === true
  const resumeIfLeaving = (event: { relatedTarget: EventTarget | null }) => {
    if (!isWithinGallery(event.relatedTarget)) {
      rotation.resumeFromInteraction()
    }
  }

  // A cached sample from a visible surface must not paint or load art on a
  // surface this viewport hides (for example Roll's wide side gallery below xl).
  if (!enabled || !scene) return null

  return (
    <section
      ref={galleryRef}
      className={`ambient-gallery ambient-gallery--${composition} ${wideOnly ? 'ambient-gallery--wide' : ''}`}
      data-testid={`ambient-gallery-${composition}`}
      data-interaction-paused={rotation.interacting}
      aria-label="Your collection cover showcase"
      onPointerOver={rotation.pauseForInteraction}
      onMouseOver={rotation.pauseForInteraction}
      onPointerOut={resumeIfLeaving}
      onMouseOut={resumeIfLeaving}
      onFocusCapture={rotation.pauseForInteraction}
      onBlurCapture={(event) => {
        if (!isWithinGallery(event.relatedTarget)) {
          rotation.resumeFromInteraction()
        }
      }}
    >
      {/* Decorative artwork: no focus stops, no alternative text, no clicks. */}
      <div className="ambient-gallery__art" aria-hidden="true">
        <div className="ambient-gallery__mosaic" key={`art-${sceneIndex}`}>
          {displayedIssues.map((issue) => (
            <AmbientCover key={issue.issue_id} issue={issue} />
          ))}
        </div>
      </div>

      <div className="ambient-gallery__foreground">
        <div key={`scene-${sceneIndex}`} className="ambient-gallery__scene">
          <SceneCaption scene={scene} />
        </div>
        {scenes.length > 1 ? (
          <div className="ambient-gallery__controls" role="group" aria-label="Cover showcase slideshow">
            <button
              type="button"
              className="action-quiet ambient-gallery__control"
              onClick={rotation.previous}
              aria-label="Previous cover scene"
            >
              <span aria-hidden="true">‹</span>
            </button>
            <button
              type="button"
              className="action-quiet ambient-gallery__control"
              onClick={rotation.toggle}
              aria-pressed={rotation.paused}
              aria-label={rotation.paused ? 'Play cover slideshow' : 'Pause cover slideshow'}
            >
              <span aria-hidden="true">{rotation.paused ? '▶' : '❚❚'}</span>
            </button>
            <button
              type="button"
              className="action-quiet ambient-gallery__control"
              onClick={rotation.next}
              aria-label="Next cover scene"
            >
              <span aria-hidden="true">›</span>
            </button>
          </div>
        ) : null}
      </div>
      {data?.coverage_note ? <p className="ambient-gallery__note">{data.coverage_note}</p> : null}
    </section>
  )
}

export default AmbientCoverGallery
