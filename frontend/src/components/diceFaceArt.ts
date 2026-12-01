import type { DiceFaceArt, DiceSide } from './diceTypes'
import { isDiceSide } from './diceTypes'

export type DiceFaceArtState = 'art' | 'missing-art' | 'unused'

export interface ResolvedDiceFaceArt extends DiceFaceArt {
  state: DiceFaceArtState
}

export interface SquareCoverCrop {
  sourceX: number
  sourceY: number
  sourceSize: number
}

const REAL_SOLID_FACE_COUNTS: Record<Extract<DiceSide, 2 | 4 | 6 | 8 | 10 | 12 | 20>, number> = {
  2: 2,
  4: 4,
  6: 6,
  8: 8,
  10: 10,
  12: 12,
  20: 20,
}

/** Number of atlas tiles occupied by a real die or coin. Unsupported values use the d6 fallback. */
export function getDiceFaceCount(sides: number): number {
  if (!isDiceSide(sides)) return 6
  if (sides === 30 || sides === 50 || sides === 100) return sides
  return REAL_SOLID_FACE_COUNTS[sides]
}

/**
 * Resolve the authoritative pool descriptors to one entry per physical face.
 * Face numbers stay one-based and stable: the backend roll result is already
 * the one-based pool index, and the renderer derives winner orientation from
 * the same numbered atlas tiles.
 */
export function resolveDiceFaceArt(
  faceArt: readonly DiceFaceArt[] | null | undefined,
  sides: number,
): ResolvedDiceFaceArt[] {
  const faceCount = getDiceFaceCount(sides)
  const byFace = new Map<number, DiceFaceArt>()

  for (const entry of faceArt ?? []) {
    if (!entry || !Number.isInteger(entry.face)) continue
    if (entry.face < 1 || entry.face > faceCount) continue
    byFace.set(entry.face, entry)
  }

  return Array.from({ length: faceCount }, (_, index) => {
    const face = index + 1
    const entry = byFace.get(face)
    if (!entry) {
      return {
        face,
        issueId: null,
        threadId: null,
        coverUrl: null,
        identityLabel: `Face ${face} is unused`,
        state: 'unused',
      }
    }
    return {
      ...entry,
      state: entry.coverUrl ? 'art' : 'missing-art',
    }
  })
}

/**
 * Select the exact face the current authoritative result settles on. D2 is
 * strictly binary even when a stale result from a larger die is still present.
 */
export function getWinningDiceFaceArt(
  faceArt: readonly DiceFaceArt[] | null | undefined,
  sides: number,
  value: number,
): ResolvedDiceFaceArt {
  const faces = resolveDiceFaceArt(faceArt, sides)
  const boundedFace = sides === 2
    ? (value === 2 ? 2 : 1)
    : Math.max(1, Math.min(Math.trunc(value) || 1, faces.length))
  return faces[boundedFace - 1]
}

/**
 * Center crop a rectangular cover to a square texture region. Preserves aspect
 * ratio and never letterboxes or stretches the original artwork.
 */
export function getSquareCoverCrop(sourceWidth: number, sourceHeight: number, verticalAlignment = 0.5): SquareCoverCrop | null {
  if (!Number.isFinite(sourceWidth) || !Number.isFinite(sourceHeight)) return null
  if (sourceWidth <= 0 || sourceHeight <= 0) return null

  const sourceSize = Math.min(sourceWidth, sourceHeight)
  return {
    sourceX: (sourceWidth - sourceSize) / 2,
    sourceY: (sourceHeight - sourceSize) * Math.max(0, Math.min(1, verticalAlignment)),
    sourceSize,
  }
}
