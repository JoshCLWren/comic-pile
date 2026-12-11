import type { DiceFaceArt } from '../../components/diceTypes'
import { coverUrlForDisplay } from '../../utils/coverImageSource'

/** One eased transport from the projected face to the Rate artwork (#6638). */
export const COVER_TRANSPORT_MS = 320
/** Opacity-only upgrade from the medium cover to the decoded original (#6638). */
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

/**
 * Source geometry for the forward flight is the visible projected winning face
 * in the live renderer (#6638), never the full canvas: the canvas is much wider
 * than the comic face, so expanding from it made the cover appear to zoom out.
 * The canvas remains the honest fallback when the face has no projected art
 * (a numeral-only or WebGL-fallback die).
 */
export function readDieRect(face?: number | null): TransitionRect | null {
  if (typeof document === 'undefined') return null
  const projected = face == null
    ? null
    : visibleRectFrom(
        document.querySelector(`#main-die-3d .dice-art-layer img[data-die-face="${face}"]`),
      )
  return (
    projected ??
    rectFrom(document.querySelector('#main-die-3d canvas')) ??
    rectFrom(document.querySelector('.dice-3d'))
  )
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
  return entry?.coverUrl ? coverUrlForDisplay(entry.coverUrl, 'featured') : null
}

/**
 * Resolve the reverse destination in the *newly authoritative* pool. Thread id
 * wins because an issue can be remapped; issue id alone is the fallback for
 * entries whose thread identity changed. Issue 0 is a real id and is compared
 * with `??`, never truthiness.
 */
export function faceForSettledIdentity(
  pool: readonly TransitionPoolEntry[],
  identity: SettledFaceIdentity,
): number | null {
  const byThread = identity.threadId == null ? undefined :
    pool.find((entry) => entry.id === identity.threadId)
  const match = byThread ?? (
    identity.issueId == null ? undefined :
      pool.find((entry) => (entry.issue_id ?? null) === identity.issueId)
  )
  if (!match) return null
  const face = pool.indexOf(match) + 1
  return face > 0 ? face : null
}

interface RatingExitActions {
  onCancel: () => void
  onSubmitRating: (finishSession: boolean) => void
  onSnooze?: () => void
  onReroll?: () => Promise<void> | void
}

/**
 * Records Rate artwork bounds on every exit intent while leaving the original
 * mutation callbacks untouched. The domain write still starts synchronously;
 * only the decorative reverse flight is deferred until after Rate closes.
 */
export function withExitTransition<T extends RatingExitActions>(
  data: T,
  noteExit: () => void,
): T {
  return {
    ...data,
    onCancel: () => {
      noteExit()
      data.onCancel()
    },
    onSubmitRating: (finishSession: boolean) => {
      noteExit()
      data.onSubmitRating(finishSession)
    },
    onSnooze: () => {
      noteExit()
      data.onSnooze?.()
    },
    onReroll: () => {
      noteExit()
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
