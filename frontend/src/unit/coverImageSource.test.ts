import { beforeEach, describe, expect, it } from 'vitest'
import {
  COVER_IMAGE_CACHE_LIMIT,
  clearCoverImageCache,
  coverUrlForDisplay,
  getCoverImage,
  isCoverImageWarm,
  isSafeCoverUrl,
  isSafeExternalLink,
  preloadCoverImage,
  rememberLoadedCoverImage,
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
    expect(coverUrlForDisplay(ORIGINAL, 'hero')).toBe(
      'https://comicvine.gamespot.com/a/uploads/scale_large/11/117763/2403520-cover.jpg',
    )
    expect(coverUrlForDisplay(ORIGINAL, 'full')).toBe(ORIGINAL)
  })

  it('does not rewrite unknown providers or avatar crops', () => {
    const other = 'https://images.example.test/cover.jpg'
    const avatar = 'https://comicvine.gamespot.com/a/uploads/square_avatar/11/117763/cover.jpg'
    expect(coverUrlForDisplay(other, 'compact')).toBe(other)
    expect(coverUrlForDisplay(other, 'hero')).toBe(other)
    expect(coverUrlForDisplay(avatar, 'compact')).toBe(avatar)
    expect(coverUrlForDisplay(avatar, 'hero')).toBe(avatar)
    expect(coverUrlForDisplay(null, 'compact')).toBeNull()
  })

  it('treats local-file and other unsafe schemes as missing art (#7128)', () => {
    for (const unsafe of [
      'file:///home/reader/cover.jpg',
      'file://host/share/cover.jpg',
      'FILE:///C:/covers/x.jpg',
      ' file:///covers/x.jpg ',
      'java\tscript:alert(1)',
      'javascript:alert(1)',
      'vbscript:msgbox(1)',
      'ftp://example.test/cover.jpg',
      'data:text/html,<script>alert(1)</script>',
      // A bare image type with no `;`/`,` delimiter or payload is rejected on
      // the frontend, Rust and SQL sides alike (#7128 alignment).
      'data:image/png',
      'data:image/svg+xml',
    ]) {
      expect(isSafeCoverUrl(unsafe), unsafe).toBe(false)
      expect(coverUrlForDisplay(unsafe, 'compact'), unsafe).toBeNull()
      expect(coverUrlForDisplay(unsafe, 'full'), unsafe).toBeNull()
    }
  })

  it('preserves valid neighboring cover URLs', () => {
    for (const valid of [
      'https://images.example.test/cover.jpg',
      'http://images.example.test/cover.jpg',
      '/covers/local.jpg',
      'covers/relative.jpg',
      '//cdn.example.test/cover.jpg',
      'blob:https://comic-pile.vercel.app/9c0ffee0-1234-5678-9abc-def012345678',
      'data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==',
      'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg"/>',
    ]) {
      expect(isSafeCoverUrl(valid), valid).toBe(true)
      expect(coverUrlForDisplay(valid, 'compact'), valid).toBe(valid)
    }
    expect(isSafeCoverUrl('')).toBe(false)
    expect(isSafeCoverUrl('   ')).toBe(false)
    expect(isSafeCoverUrl(null)).toBe(false)
    expect(isSafeCoverUrl(undefined)).toBe(false)
  })

  it('only allows http(s) and relative provider links', () => {
    expect(isSafeExternalLink('https://comicvine.gamespot.com/issues/1')).toBe(true)
    expect(isSafeExternalLink('http://comicvine.gamespot.com/issues/1')).toBe(true)
    expect(isSafeExternalLink('/thread/1')).toBe(true)
    expect(isSafeExternalLink('file:///etc/passwd')).toBe(false)
    expect(isSafeExternalLink('javascript:alert(1)')).toBe(false)
    expect(isSafeExternalLink('data:image/png;base64,AAAA')).toBe(false)
    expect(isSafeExternalLink('blob:https://example.test/x')).toBe(false)
    expect(isSafeExternalLink('')).toBe(false)
    expect(isSafeExternalLink(null)).toBe(false)
  })

  it('never starts a preload or remembers an unsafe URL', async () => {
    const spy = spyOnImages()
    try {
      expect(getCoverImage('file:///covers/x.jpg')).toBeNull()
      await expect(preloadCoverImage('file:///covers/x.jpg')).resolves.toBeUndefined()
      expect(spy.created).toHaveLength(0)
      const createdBefore = spy.created.length
      const image = loadedImage()
      // The helper's own element is test scaffolding, not a cover request.
      expect(spy.created).toHaveLength(createdBefore + 1)
      rememberLoadedCoverImage('file:///covers/x.jpg', image)
      expect(isCoverImageWarm('file:///covers/x.jpg')).toBe(false)
      // Repeated attempts stay inert: no further element is created for the value.
      expect(getCoverImage('FILE:///covers/x.jpg')).toBeNull()
      expect(spy.created).toHaveLength(createdBefore + 1)
    } finally {
      spy.restore()
    }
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

function loadedImage(): HTMLImageElement {
  const image = new Image()
  Object.defineProperty(image, 'complete', { value: true, configurable: true })
  Object.defineProperty(image, 'naturalWidth', { value: 150, configurable: true })
  Object.defineProperty(image, 'naturalHeight', { value: 225, configurable: true })
  return image
}

describe('bounded recency-aware cover retention (#6723)', () => {
  it('evicts the least recently used URL instead of the oldest insertion', () => {
    const spy = spyOnImages()
    try {
      const urls = Array.from(
        { length: COVER_IMAGE_CACHE_LIMIT },
        (_, index) => `https://images.example.test/cover-${index}.jpg`,
      )
      const first = getCoverImage(urls[0])
      const second = getCoverImage(urls[1])
      urls.slice(2).forEach((url) => getCoverImage(url))

      // Accessing the first entry refreshes its recency; the untouched second
      // entry is now the oldest and must be the one evicted.
      expect(getCoverImage(urls[0])).toBe(first)
      getCoverImage('https://images.example.test/new-cover.jpg')

      expect(getCoverImage(urls[0])).toBe(first)
      expect(getCoverImage(urls[1])).not.toBe(second)
      expect(spy.created.length).toBe(COVER_IMAGE_CACHE_LIMIT + 2)
    } finally {
      spy.restore()
    }
  })

  it('records a rendered exact variant as warm without starting a request', () => {
    const spy = spyOnImages()
    try {
      const url = coverUrlForDisplay(ORIGINAL, 'compact') ?? ORIGINAL
      const rendered = loadedImage()
      const createdBefore = spy.created.length
      rememberLoadedCoverImage(url, rendered)

      expect(isCoverImageWarm(url)).toBe(true)
      expect(getCoverImage(url)).toBe(rendered)
      expect(spy.created).toHaveLength(createdBefore)
    } finally {
      spy.restore()
    }
  })

  it('does not treat a still-loading or different variant as warm', () => {
    const spy = spyOnImages()
    try {
      const compact = coverUrlForDisplay(ORIGINAL, 'compact') ?? ORIGINAL
      const standard = coverUrlForDisplay(ORIGINAL, 'standard') ?? ORIGINAL
      preloadCoverImage(compact)
      expect(isCoverImageWarm(compact)).toBe(false)
      rememberLoadedCoverImage(compact, loadedImage())
      expect(isCoverImageWarm(compact)).toBe(true)
      expect(isCoverImageWarm(standard)).toBe(false)
    } finally {
      spy.restore()
    }
  })

  it('settles an in-flight load even after its entry is evicted', async () => {
    const spy = spyOnImages()
    try {
      const url = 'https://images.example.test/in-flight.jpg'
      const settled = preloadCoverImage(url)
      const inFlight = spy.created[0]
      for (let index = 0; index < COVER_IMAGE_CACHE_LIMIT; index += 1) {
        getCoverImage(`https://images.example.test/fill-${index}.jpg`)
      }
      expect(isCoverImageWarm(url)).toBe(false)

      inFlight.onload?.(new Event('load'))
      await expect(settled).resolves.toBeUndefined()
    } finally {
      spy.restore()
    }
  })

  it('drops retained pixels when the account session ends', () => {
    const spy = spyOnImages()
    try {
      const url = 'https://images.example.test/account-cover.jpg'
      rememberLoadedCoverImage(url, loadedImage())
      expect(isCoverImageWarm(url)).toBe(true)
      clearCoverImageCache()
      expect(isCoverImageWarm(url)).toBe(false)
    } finally {
      spy.restore()
    }
  })
})
