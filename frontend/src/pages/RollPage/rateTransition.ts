import type { DiceFaceArt } from '../../components/diceTypes'
import { coverUrlForDisplay } from '../../utils/coverImageSource'

/** One eased transport from the projected face to the Rate artwork (#6638). */
export const COVER_TRANSPORT_MS = 320
/** Opacity-only upgrade from the hero cover to the decoded original (#6638). */
export const COVER_CROSSFADE_MS = 120

/** Viewport-space rectangle captured immediately before a transition. */
export interface TransitionRect {
  left: number
  top: number
  width: number
  height: number
}

/** Exact face/issue identity reported by the renderer when it settles. */
export interface SettledFaceIdentity {
  face: number
  issueId: number | null
  threadId: number | null
}

/** One authoritative pool entry, as projected by the Roll committed-pool hook. */
export interface TransitionPoolEntry {
  id: number
  issue_id?: number | null
}

function rectFrom(element: Element | null): TransitionRect | null {
  if (element == null) return null
  const rect = element.getBoundingClientRect()
  if (rect.width === 0 || rect.height === 0) return null
  return {
    left: rect.left,
    top: rect.top,
    width: rect.width,
    height: rect.height,
  }
}

/**
 * A hidden projected face still has a layout box, so visibility is part of the
 * geometry contract: only a face the renderer is actually showing may seed a
 * flight.
 */
function visibleRectFrom(element: Element | null): TransitionRect | null {
  if (element == null) return null
  if (typeof window !== 'undefined') {
    const style = window.getComputedStyle(element)
    if (style.display === 'none' || style.visibility === 'hidden') return null
  }
  return rectFrom(element)
}

/** The exact projected face image, if the renderer painted one. */
function projectedFaceImage(face?: number | null): HTMLImageElement | null {
  if (typeof document === 'undefined' || face == null) return null
  return document.querySelector<HTMLImageElement>(
    `#main-die-3d .dice-art-layer img[data-die-face="${face}"]`,
  )
}

/**
 * Source geometry for a flight is the visible projected face artwork in the
 * live renderer (#6638), never the full canvas or die container: both are much
 * larger than the comic face, so expanding from them made the cover appear to
 * zoom out. A hidden or absent face image has no honest flight geometry.
 */
export function readDieRect(face?: number | null): TransitionRect | null {
  if (typeof document === 'undefined') return null
  return visibleRectFrom(projectedFaceImage(face))
}

/**
 * Visibility gate for the readable settled-face pause (#7388). Prefer the
 * projected face image; when no face image is projected (no cover art), fall
 * back to the die canvas so a visible settled die still gets a pause.
 */
export function readDieVisibleRect(face?: number | null): TransitionRect | null {
  if (typeof document === 'undefined') return null
  const image = projectedFaceImage(face)
  if (image != null) return visibleRectFrom(image)
  // The canvas fallback is subject to the same visibility contract: a hidden
  // canvas with a layout box is not a readable settled die.
  return visibleRectFrom(document.querySelector('#main-die-3d canvas'))
}

/**
 * Exact cover URL already painted on the projected face image. The die art
 * layer requests the hero variant, so this is the honest same-issue
 * fallback while the Rate cover loads (#6638, #7087).
 */
export function readDieFaceCoverSrc(face?: number | null): string | null {
  const image = projectedFaceImage(face)
  if (image == null || !image.complete || image.naturalWidth === 0) return null
  return image.currentSrc || image.src || null
}

/**
 * True while the projected face still waits for its hero cover. The medium
 * cover it paints then is a stand-in, not a fallback for a failed hero, so the
 * Rate warm layer still upgrades to the hero when it lands (STEER-33).
 */
export function isDieFaceHeroPending(face?: number | null): boolean {
  return projectedFaceImage(face)?.dataset.heroState === 'pending'
}

/** Destination geometry for the reverse flight is the Rate artwork region. */
export function readRateRect(): TransitionRect | null {
  if (typeof document === 'undefined') return null
  return rectFrom(document.querySelector('.roll-rate-art'))
}

/**
 * Direct, client-side cover URL for the exact settled face. The card projection
 * already carries a provider URL; resizing it keeps the same source and never
 * routes bytes through an application proxy (owner directive, #6104).
 */
export function coverUrlForSettledFace(
  faceArt: readonly DiceFaceArt[],
  face: number,
): string | null {
  const entry = faceArt.find((art) => art.face === face)
  return entry?.coverUrl ? coverUrlForDisplay(entry.coverUrl, 'hero') : null
}

/**
 * Resolve the reverse destination in the *newly authoritative* pool. The
 * refreshed entry must still project the exact issue that was rated: a thread
 * that survived but advanced to its next issue is a different comic, so
 * animating the old cover toward it would lie (#6638). Issue 0 is a real id
 * and is compared with `===`, never truthiness.
 */
export function faceForSettledIdentity(
  pool: readonly TransitionPoolEntry[],
  identity: SettledFaceIdentity,
): number | null {
  if (identity.issueId == null) return null
  const index = pool.findIndex((entry) => (entry.issue_id ?? null) === identity.issueId)
  return index >= 0 ? index + 1 : null
}

interface RatingExitActions {
  onCancel: () => void
  onSubmitRating: (finishSession: boolean) => void
  onSnooze?: () => void
  onReroll?: () => Promise<void> | void
}

export type RatingExitIntent = 'committed' | 'dismissed'

/**
 * Records Rate artwork bounds and the exit intent on every exit action while
 * leaving the original mutation callbacks untouched. The domain write still
 * starts synchronously; only the decorative reverse flight is deferred until
 * after Rate closes. The intent is advisory to the viewport: only a submitted
 * save must anchor the Roll stage instantly (#7301); dismissals stay smooth.
 */
export function withExitTransition<T extends RatingExitActions>(
  data: T,
  noteExit: (intent: RatingExitIntent) => void,
): T {
  return {
    ...data,
    onCancel: () => {
      noteExit('dismissed')
      data.onCancel()
    },
    onSubmitRating: (finishSession: boolean) => {
      noteExit('committed')
      data.onSubmitRating(finishSession)
    },
    onSnooze: () => {
      noteExit('dismissed')
      data.onSnooze?.()
    },
    onReroll: () => {
      noteExit('dismissed')
      return data.onReroll?.()
    },
  }
}

/**
 * Reduced-motion and fallback settles reach Rate through the command path
 * without a renderer callback. Fall back to the exact command identity so the
 * workspace still reports which face won (#6031).
 */
export function resolveSettleSignal(
  reported: SettledFaceIdentity | null,
  isRatingView: boolean,
  spin: { face: number; issueId?: number | null; threadId?: number | null } | null,
): SettledFaceIdentity | null {
  if (reported != null) return reported
  if (!isRatingView || spin == null) return null
  return { face: spin.face, issueId: spin.issueId ?? null, threadId: spin.threadId ?? null }
}
