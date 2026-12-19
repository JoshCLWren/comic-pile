import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render } from '../test/renderWithQueryClient'
import ImageWithLoading, { WarmCoverImage } from '../components/ImageWithLoading'
import {
  rememberLoadedCoverImage,
  resetCoverImageCacheForTests,
} from '../utils/coverImageSource'

function getImage(container: HTMLElement): HTMLImageElement {
  const image = container.querySelector('img')
  if (!image) throw new Error('Image element not found')
  return image
}

beforeEach(() => {
  resetCoverImageCacheForTests()
})

describe('ImageWithLoading network ownership (issue #6720)', () => {
  function trackDetachedImageRequests() {
    const OriginalImage = globalThis.Image
    const created: HTMLImageElement[] = []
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

  it('never starts a detached image request for an ordinary lazy mount', () => {
    const tracker = trackDetachedImageRequests()
    try {
      render(<ImageWithLoading src="https://example.com/offscreen-cover.jpg" alt="Cover" />)
      expect(tracker.created).toHaveLength(0)
    } finally {
      tracker.restore()
    }
  })

  it('lets an eager mount own its single request without a fallback preload', () => {
    const tracker = trackDetachedImageRequests()
    try {
      const { container } = render(
        <ImageWithLoading src="https://example.com/hero-cover.jpg" alt="Hero cover" loading="eager" />,
      )
      expect(container.querySelectorAll('img')).toHaveLength(1)
      expect(tracker.created).toHaveLength(0)
    } finally {
      tracker.restore()
    }
  })

  it('renders responsive sources without a detached fallback preload', () => {
    const tracker = trackDetachedImageRequests()
    try {
      const { container } = render(
        <ImageWithLoading
          src="https://example.com/cover-fallback.jpg"
          alt="Cover"
          sources={[
            {
              srcSet: 'https://example.com/cover-selected.webp 1x',
              type: 'image/webp',
            },
          ]}
        />,
      )
      expect(tracker.created).toHaveLength(0)
      const picture = container.querySelector('picture')
      expect(picture).not.toBeNull()
      expect(picture?.querySelector('source')).toHaveAttribute(
        'srcset',
        'https://example.com/cover-selected.webp 1x',
      )
      // Only the DOM selects a source; the unused fallback is not preloaded.
      expect(container.querySelectorAll('img')).toHaveLength(1)
    } finally {
      tracker.restore()
    }
  })

  it('does not start a detached request after a render cycle or a source change', () => {
    const tracker = trackDetachedImageRequests()
    try {
      const { rerender } = render(
        <ImageWithLoading src="https://example.com/first-cover.jpg" alt="Cover" />,
      )
      rerender(<ImageWithLoading src="https://example.com/second-cover.jpg" alt="Cover" />)
      expect(tracker.created).toHaveLength(0)
    } finally {
      tracker.restore()
    }
  })
})

describe('warm cover revisits (issue #6723)', () => {
  function paintedCover(url: string): HTMLImageElement {
    const image = new Image()
    image.src = url
    Object.defineProperty(image, 'complete', { value: true, configurable: true })
    Object.defineProperty(image, 'naturalWidth', { value: 150, configurable: true })
    Object.defineProperty(image, 'naturalHeight', { value: 225, configurable: true })
    return image
  }

  it('paints a previously loaded exact variant without a spinner or fade', () => {
    const url = 'https://example.com/remembered-cover.jpg'
    rememberLoadedCoverImage(url, paintedCover(url))

    const { container, queryByRole } = render(
      <ImageWithLoading src={url} alt="Remembered cover" />,
    )

    expect(queryByRole('status')).not.toBeInTheDocument()
    const image = getImage(container)
    expect(image).toHaveClass('opacity-100')
    expect(image).not.toHaveClass('opacity-0')
  })

  it('never treats a different exact URL as warm art', () => {
    const warm = 'https://example.com/scale_small-cover.jpg'
    rememberLoadedCoverImage(warm, paintedCover(warm))

    const { container, getByRole } = render(
      <ImageWithLoading src="https://example.com/scale_medium-cover.jpg" alt="Other cover" />,
    )

    expect(getByRole('status')).toBeInTheDocument()
    expect(getImage(container)).toHaveClass('opacity-0')
  })

  it('makes the next mount warm after this one successfully loads', () => {
    const url = 'https://example.com/first-render-cover.jpg'
    const first = render(<ImageWithLoading src={url} alt="Cover" />)
    const loaded = getImage(first.container)
    Object.defineProperty(loaded, 'complete', { value: true, configurable: true })
    Object.defineProperty(loaded, 'naturalWidth', { value: 300, configurable: true })
    fireEvent.load(loaded)
    first.unmount()

    const second = render(<ImageWithLoading src={url} alt="Cover" />)
    expect(second.queryByRole('status')).not.toBeInTheDocument()
    expect(getImage(second.container)).toHaveClass('opacity-100')
  })
})


describe('ImageWithLoading unsafe cover URLs (#7128)', () => {
  it('emits no img load for a local-file URL and does not retry on rerender', () => {
    resetCoverImageCacheForTests()
    const onError = vi.fn()
    const { container, rerender } = render(
      <ImageWithLoading src="file:///covers/local.jpg" alt="Cover" onError={onError} />,
    )
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelector('[src*="file:"]')).toBeNull()
    expect(onError).not.toHaveBeenCalled()

    rerender(<ImageWithLoading src="file:///covers/local.jpg" alt="Cover" onError={onError} />)
    rerender(<ImageWithLoading src="file:///covers/local.jpg" alt="Cover" onError={onError} />)
    expect(container.querySelector('img')).toBeNull()
    expect(onError).not.toHaveBeenCalled()
  })

  it('holds the reserved footprint and placeholder surface for an unsafe URL', () => {
    resetCoverImageCacheForTests()
    const { container } = render(
      <ImageWithLoading
        src="file:///covers/local.jpg"
        alt="Cover"
        width={80}
        height={120}
        placeholderClassName="animate-pulse"
        className="cover-frame"
      />,
    )
    expect(container.querySelector('img')).toBeNull()
    const reserved = container.querySelector<HTMLDivElement>('div.cover-frame')
    expect(reserved).not.toBeNull()
    expect(reserved).toHaveClass('animate-pulse')
    expect(reserved?.style.width).toBe('80px')
    expect(reserved?.style.height).toBe('120px')
  })

  it('still renders valid neighboring artwork', () => {
    resetCoverImageCacheForTests()
    const { container } = render(
      <ImageWithLoading src="https://example.com/valid-cover.jpg" alt="Cover" />,
    )
    expect(container.querySelector('img')).toHaveAttribute('src', 'https://example.com/valid-cover.jpg')
  })

  it('drops unsafe srcset candidates while keeping safe ones', () => {
    resetCoverImageCacheForTests()
    const { container } = render(
      <ImageWithLoading
        src="https://example.com/cover.jpg"
        srcSet="file:///covers/bad.jpg 240w, https://example.com/cover-240.jpg 240w"
        alt="Cover"
      />,
    )
    const img = container.querySelector('img')
    expect(img).toHaveAttribute('src', 'https://example.com/cover.jpg')
    expect(img?.getAttribute('srcset')).toContain('https://example.com/cover-240.jpg')
    expect(img?.getAttribute('srcset')).not.toContain('file:')
  })

  it('drops a descriptor orphaned by a dropped unsafe candidate', () => {
    resetCoverImageCacheForTests()
    const { container } = render(
      <ImageWithLoading
        src="https://example.com/cover.jpg"
        // The comma is attached to the unsafe URL, so `1x` reaches candidate
        // position as a bare token; it belonged to the dropped candidate and
        // must not be emitted as its own relative URL (#7128 hygiene).
        srcSet="file:///covers/bad.jpg, 1x, https://example.com/cover-240.jpg 240w"
        alt="Cover"
      />,
    )
    const img = container.querySelector('img')
    expect(img?.getAttribute('srcset')).toBe('https://example.com/cover-240.jpg 240w')
    expect(img?.getAttribute('srcset')).not.toContain('file:')
  })

  it('preserves commas inside valid image URLs and keeps their descriptors', () => {
    const inline = 'data:image/png;base64,AAAA'
    const image = 'https://example.com/cover,variant.png'
    const cover = 'https://example.com/cover.png'
    const { container } = render(
      <ImageWithLoading
        src={cover}
        srcSet={`${inline} 1x, ${image} 2x`}
        sources={[{ type: 'image/png', srcSet: `${image} 1x, ${inline} 2x` }]}
        alt="Cover"
      />,
    )
    expect(container.querySelector('img')).toHaveAttribute('srcset', `${inline} 1x, ${image} 2x`)
    expect(container.querySelector('source')).toHaveAttribute('srcset', `${image} 1x, ${inline} 2x`)
  })

  it('renders no warm cover for an unsafe URL', () => {
    resetCoverImageCacheForTests()
    const { container } = render(
      <WarmCoverImage src="file:///covers/local.jpg" className="warm" testId="warm-cover" />,
    )
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelector('[data-testid="warm-cover"]')).not.toBeNull()
  })
})
