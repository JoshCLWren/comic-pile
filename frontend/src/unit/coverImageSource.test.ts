import { beforeEach, describe, expect, it } from 'vitest'
import {
  coverUrlForDisplay,
  getCoverImage,
  preloadCoverImage,
  resetCoverImageCacheForTests,
} from '../utils/coverImageSource'

const ORIGINAL = 'https://comicvine.gamespot.com/a/uploads/original/11/117763/2403520-cover.jpg'

interface ImageSpy {
  created: HTMLImageElement[]
  restore: () => void
}

function spyOnImages(): ImageSpy {
  const created: HTMLImageElement[] = []
  const OriginalImage = globalThis.Image
  class TrackingImage extends OriginalImage {
    constructor() {
      super()
      created.push(this)
    }
  }
  globalThis.Image = TrackingImage
  return {
    created,
    restore: () => {
      globalThis.Image = OriginalImage
    },
  }
}

beforeEach(() => {
  resetCoverImageCacheForTests()
})

describe('Comic Vine cover display variants', () => {
  it('uses the smallest variant that fits each display size', () => {
    expect(coverUrlForDisplay(ORIGINAL, 'compact')).toBe(
      'https://comicvine.gamespot.com/a/uploads/scale_small/11/117763/2403520-cover.jpg',
    )
    expect(coverUrlForDisplay(ORIGINAL, 'standard')).toBe(
      'https://comicvine.gamespot.com/a/uploads/scale_medium/11/117763/2403520-cover.jpg',
    )
    expect(coverUrlForDisplay(ORIGINAL, 'featured')).toBe(
      'https://comicvine.gamespot.com/a/uploads/scale_medium/11/117763/2403520-cover.jpg',
    )
    expect(coverUrlForDisplay(ORIGINAL, 'full')).toBe(ORIGINAL)
  })

  it('does not rewrite unknown providers or avatar crops', () => {
    const other = 'https://images.example.test/cover.jpg'
    const avatar = 'https://comicvine.gamespot.com/a/uploads/square_avatar/11/117763/cover.jpg'
    expect(coverUrlForDisplay(other, 'compact')).toBe(other)
    expect(coverUrlForDisplay(avatar, 'compact')).toBe(avatar)
    expect(coverUrlForDisplay(null, 'compact')).toBeNull()
  })
})

describe('shared cover image cache', () => {
  it('requests a cover only once when two surfaces ask for the same URL', () => {
    const spy = spyOnImages()
    try {
      const compact = coverUrlForDisplay(ORIGINAL, 'compact') ?? ORIGINAL
      const first = getCoverImage(compact)
      const second = getCoverImage(compact)
      expect(first).toBe(second)
      expect(spy.created).toHaveLength(1)
      expect(spy.created[0]?.getAttribute('src')).toBe(compact)
      void preloadCoverImage(compact)
      expect(spy.created).toHaveLength(1)
    } finally {
      spy.restore()
    }
  })

  it('settles one load promise for every preload of the same URL', async () => {
    const spy = spyOnImages()
    try {
      const url = 'https://comicvine.gamespot.com/a/uploads/scale_small/9/99/cover.jpg'
      const first = preloadCoverImage(url)
      const second = preloadCoverImage(url)
      expect(first).toBe(second)
      spy.created[0]?.onload?.(new Event('load'))
      await expect(first).resolves.toBeUndefined()
      expect(spy.created).toHaveLength(1)
    } finally {
      spy.restore()
    }
  })

  /**
   * #6720: the deliberate Roll/Rate transition warm-up keeps its promise
   * contract. Shared rendering no longer calls this; only the exact active
   * transition does, and one exact URL still shares a single bounded request.
   */
  it('keeps explicit transition preload working and deduped per exact URL', async () => {
    const spy = spyOnImages()
    try {
      const medium = 'https://comicvine.gamespot.com/a/uploads/scale_medium/3/33/transition.jpg'
      const image = getCoverImage(medium)
      const first = preloadCoverImage(medium)
      const second = preloadCoverImage(medium)
      expect(first).toBe(second)
      expect(spy.created).toHaveLength(1)
      expect(spy.created[0]).toBe(image)
      expect(spy.created[0]?.getAttribute('src')).toBe(medium)

      // A genuinely different display variant is a distinct bounded request.
      const original = coverUrlForDisplay(medium, 'full') ?? medium
      expect(original).not.toBe(medium)
      preloadCoverImage(original)
      expect(spy.created).toHaveLength(2)

      spy.created[0]?.onload?.(new Event('load'))
      await expect(first).resolves.toBeUndefined()
    } finally {
      spy.restore()
    }
  })

  it('warms Comic Vine artwork in the same no-CORS mode as the displayed cover', () => {
    const spy = spyOnImages()
    try {
      const compact = coverUrlForDisplay(ORIGINAL, 'compact') ?? ORIGINAL
      const display = getCoverImage(compact)
      expect(display?.crossOrigin).toBeNull()
      expect(display?.getAttribute('src')).toBe(compact)
    } finally {
      spy.restore()
    }
  })

  it('evicts a failed preload so the next request can retry the same URL', async () => {
    const spy = spyOnImages()
    try {
      const url = coverUrlForDisplay(ORIGINAL, 'compact') ?? ORIGINAL
      const failed = preloadCoverImage(url)
      const first = spy.created[0]
      first.onerror?.(new Event('error'))
      await expect(failed).resolves.toBeUndefined()

      const retried = preloadCoverImage(url)
      expect(spy.created).toHaveLength(2)
      expect(retried).not.toBe(failed)
      // A late failure from the first image cannot evict the second request.
      first.onerror?.(new Event('error'))
      expect(preloadCoverImage(url)).toBe(retried)
      spy.created[1].onload?.(new Event('load'))
      await expect(retried).resolves.toBeUndefined()
    } finally {
      spy.restore()
    }
  })

  it('leaves non-Comic Vine images in normal no-CORS mode', () => {
    const spy = spyOnImages()
    try {
      getCoverImage('https://images.example.test/cover.jpg')
      expect(spy.created[0]?.crossOrigin).toBeNull()
    } finally {
      spy.restore()
    }
  })

  it('keeps different display variants as distinct cached URLs', () => {
    const spy = spyOnImages()
    try {
      getCoverImage(coverUrlForDisplay(ORIGINAL, 'compact') ?? ORIGINAL)
      getCoverImage(coverUrlForDisplay(ORIGINAL, 'standard') ?? ORIGINAL)
      expect(spy.created).toHaveLength(2)
      expect(new Set(spy.created.map((image) => image.getAttribute('src'))).size).toBe(2)
    } finally {
      spy.restore()
    }
  })
})
