import { act } from '@testing-library/react'
import type { Vec2 } from '../components/diceArtProjection'
import type { DiceFaceArt } from '../components/diceTypes'
import { coverUrlForDisplay, getCoverImage } from '../utils/coverImageSource'

/** Apply a `matrix3d(...)` string to a 2D point, including the perspective divide. */
export function applyMatrix3d(matrix: string, x: number, y: number): Vec2 {
  const m = matrix.slice('matrix3d('.length, -1).split(',').map(Number)
  const w = m[3] * x + m[7] * y + m[15]
  return [(m[0] * x + m[4] * y + m[12]) / w, (m[1] * x + m[5] * y + m[13]) / w]
}

/**
 * Finish the one shared hero load of each cover URL (STEER-34 on #7445).
 * Die faces load their hero through the shared cover cache, so a test settles
 * that cached element, not the face image. A loaded cover gets intrinsic size.
 */
export async function settleSharedCovers(
  sources: ReadonlyArray<string | null>,
  outcome: 'load' | 'error' = 'load',
): Promise<void> {
  await act(async () => {
    for (const src of sources) {
      if (src == null) continue
      const image = getCoverImage(src)
      if (image == null) throw new Error(`No shared cover load for ${src}`)
      if (outcome === 'load') {
        Object.defineProperty(image, 'complete', { configurable: true, value: true })
        Object.defineProperty(image, 'naturalWidth', { configurable: true, value: 400 })
      }
      image.dispatchEvent(new Event(outcome))
    }
    await Promise.resolve()
  })
}

/** Finish the shared hero load of every covered face, so each face shows its hero. */
export async function loadFaceHeroes(art: readonly DiceFaceArt[]): Promise<void> {
  await settleSharedCovers(art.map((entry) => (entry.coverUrl ? coverUrlForDisplay(entry.coverUrl, 'hero') : null)))
}
