import type { DiceFaceArt } from '../../components/diceTypes'
import { coverUrlForDisplay } from '../../utils/coverImageSource'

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
 * Source geometry for the forward flight is the visible die face in the live
 * renderer, never a retired board tile or a remembered rectangle. The canvas
 * is measured because the settled artwork is painted inside it.
 */
export function readDieRect(): TransitionRect | null {
  if (typeof document === 'undefined') return null
  return (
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
