import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { render, waitFor, act, fireEvent } from '@testing-library/react'
import ImageWithLoading, { WarmCoverImage } from '../components/ImageWithLoading'
import { resetCoverImageCacheForTests } from '../utils/coverImageSource'

function getImage(container: HTMLElement): HTMLImageElement {
  const image = container.querySelector('img')
  if (!image) throw new Error('Image element not found')
  return image
}

beforeEach(() => {
  resetCoverImageCacheForTests()
})

describe('ImageWithLoading', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })
  it('shows loading spinner initially', () => {
    const { getByRole, queryByText } = render(
      <ImageWithLoading src="https://example.com/image.jpg" alt="" />
    )

    // Should show loading spinner (role="status")
    expect(getByRole('status')).toBeInTheDocument()

    // Placeholder shows only a bare spinner, no text message
    expect(queryByText('Loading...')).not.toBeInTheDocument()

    // Should not show the actual image yet (should be transparent)
    const img = document.querySelector('img')
    expect(img).toHaveClass('opacity-0')
    expect(img).toHaveClass('motion-reduce:transition-none')
  })

  it('overlays the spinner on reserved space without adding layout footprint', () => {
    const { getByRole, container } = render(
      <ImageWithLoading
        src="https://example.com/image.jpg"
        alt=""
        className="w-10 h-14 shrink-0"
      />
    )

    const status = getByRole('status')

    // Spinner sits in an absolutely positioned overlay so loading adds no
    // extra flex/grid footprint next to the reserved image box.
    const overlay = status.closest('div.absolute')
    expect(overlay).not.toBeNull()
    expect(overlay).toHaveClass('inset-0', 'flex', 'items-center', 'justify-center')

    // The single wrapper reserves the final image size.
    const wrapper = overlay?.parentElement
    expect(wrapper).not.toBeNull()
    expect(wrapper).toHaveClass('relative', 'w-10', 'h-14')

    // Exactly one image element is rendered for one component instance.
    expect(container.querySelectorAll('img')).toHaveLength(1)
  })

  it('can suppress the spinner when warm artwork already fills the surface', () => {
    const { queryByRole } = render(
      <ImageWithLoading src="https://example.com/original.jpg" alt="" showSpinner={false} />
    )
    expect(queryByRole('status')).not.toBeInTheDocument()
  })

  it('overrides the image opacity transition duration', () => {
    const { container } = render(
      <ImageWithLoading src="https://example.com/original.jpg" alt="" transitionDurationMs={120} />
    )
    expect(getImage(container).style.transitionDuration).toBe('120ms')
  })

  it('shows image when loaded', async () => {
    const { getByRole, queryByRole, findByAltText } = render(
      <ImageWithLoading src="https://example.com/image.jpg" alt="Test image" />
    )

    // Should show loading spinner initially
    expect(getByRole('status')).toBeInTheDocument()

    // Find the image element and simulate load
    act(() => {
      const img = document.querySelector('img')
      if (!img) {
        throw new Error('Image element not found')
      }
      img.dispatchEvent(new Event('load'))
    })

    // Should no longer show loading spinner
    expect(await waitFor(() => queryByRole('status'))).not.toBeInTheDocument()

    // Should show the image with correct alt text and be opaque
    const img = await findByAltText('Test image')
    expect(img).toHaveClass('opacity-100')
    expect(img).not.toHaveClass('opacity-0')
    expect(img).not.toHaveClass('hidden')
  })

  it('handles image error', async () => {
    const onErrorMock = vi.fn()
    const { container, getByRole, queryByRole } = render(
      <ImageWithLoading src="https://example.com/image.jpg" alt="" onError={onErrorMock} />
    )

    // Should show loading spinner initially
    expect(getByRole('status')).toBeInTheDocument()

    // Find the image element and simulate error
    act(() => {
      const img = document.querySelector('img')
      if (!img) {
        throw new Error('Image element not found')
      }
      img.dispatchEvent(new Event('error'))
    })

    // Only the real error event settles a failed request, exactly once.
    expect(onErrorMock).toHaveBeenCalledTimes(1)
    const image = getImage(container)
    expect(image).toHaveClass('hidden', 'opacity-0')
    expect(queryByRole('status')).not.toBeInTheDocument()

    fireEvent.error(image)
    expect(onErrorMock).toHaveBeenCalledTimes(1)
  })

  it('keeps a deferred lazy image pending when complete has zero intrinsic width', () => {
    vi.spyOn(HTMLImageElement.prototype, 'complete', 'get').mockReturnValue(true)
    const naturalWidth = vi.spyOn(HTMLImageElement.prototype, 'naturalWidth', 'get').mockReturnValue(0)
    const naturalHeight = vi.spyOn(HTMLImageElement.prototype, 'naturalHeight', 'get').mockReturnValue(0)
    const onLoad = vi.fn<(img: HTMLImageElement) => void>()
    const onError = vi.fn()
    const { container, getByRole, queryByRole } = render(
      <ImageWithLoading
        src="https://example.com/lazy.jpg"
        alt="Lazy cover"
        loading="lazy"
        onLoad={onLoad}
        onError={onError}
      />,
    )
    const image = getImage(container)

    expect(getByRole('status')).toBeInTheDocument()
    expect(image).toHaveClass('opacity-0')
    expect(image).not.toHaveClass('hidden')
    expect(onLoad).not.toHaveBeenCalled()
    expect(onError).not.toHaveBeenCalled()

    naturalWidth.mockReturnValue(320)
    naturalHeight.mockReturnValue(480)
    fireEvent.load(image)

    expect(queryByRole('status')).not.toBeInTheDocument()
    expect(image).toHaveClass('opacity-100')
    expect(onLoad).toHaveBeenCalledOnce()
    expect(onLoad).toHaveBeenCalledWith(image)
    expect(onError).not.toHaveBeenCalled()
  })

  it('settles a cached successful image through onLoad exactly once', () => {
    vi.spyOn(HTMLImageElement.prototype, 'complete', 'get').mockReturnValue(true)
    vi.spyOn(HTMLImageElement.prototype, 'naturalWidth', 'get').mockReturnValue(300)
    vi.spyOn(HTMLImageElement.prototype, 'naturalHeight', 'get').mockReturnValue(400)
    const onLoad = vi.fn<(img: HTMLImageElement) => void>()
    const { container, queryByRole } = render(
      <ImageWithLoading src="https://example.com/cached.jpg" alt="Cached cover" onLoad={onLoad} />,
    )
    const image = getImage(container)

    expect(queryByRole('status')).not.toBeInTheDocument()
    expect(image).toHaveClass('opacity-100')
    expect(onLoad).toHaveBeenCalledOnce()
    expect(onLoad).toHaveBeenCalledWith(image)
    expect(onLoad.mock.calls[0][0].naturalWidth).toBe(300)
    expect(onLoad.mock.calls[0][0].naturalHeight).toBe(400)

    fireEvent.load(image)
    expect(onLoad).toHaveBeenCalledOnce()
  })

  it('starts every changed source with fresh art and ignores detached request events', () => {
    const onLoad = vi.fn<(img: HTMLImageElement) => void>()
    const onError = vi.fn()
    const firstSrc = 'https://example.com/first.jpg'
    const secondSrc = 'https://example.com/second.jpg'
    const thirdSrc = 'https://example.com/third.jpg'
    const { container, getByRole, rerender } = render(
      <ImageWithLoading src={firstSrc} alt="Cover" onLoad={onLoad} onError={onError} />,
    )
    const first = getImage(container)
    fireEvent.load(first)
    expect(first).toHaveClass('opacity-100')

    rerender(<ImageWithLoading src={secondSrc} alt="Cover" onLoad={onLoad} onError={onError} />)
    const second = getImage(container)
    expect(second).not.toBe(first)
    expect(getByRole('status')).toBeInTheDocument()
    expect(second).toHaveClass('opacity-0')

    rerender(<ImageWithLoading src={thirdSrc} alt="Cover" onLoad={onLoad} onError={onError} />)
    const third = getImage(container)
    expect(third).not.toBe(second)
    expect(third).toHaveClass('opacity-0')

    fireEvent.error(first)
    fireEvent.error(second)
    fireEvent.load(second)
    expect(onError).not.toHaveBeenCalled()
    expect(onLoad).toHaveBeenCalledOnce()
    expect(third).toHaveClass('opacity-0')

    fireEvent.load(third)
    expect(third).toHaveClass('opacity-100')
    expect(onLoad).toHaveBeenCalledTimes(2)
    expect(onLoad).toHaveBeenLastCalledWith(third)
  })

  it('resets the request when a responsive source changes without changing src', () => {
    const src = 'https://example.com/fallback.jpg'
    const { container, getByRole, rerender } = render(
      <ImageWithLoading src={src} srcSet="https://example.com/small.jpg 240w" alt="Cover" />,
    )
    const first = getImage(container)
    fireEvent.load(first)
    expect(first).toHaveClass('opacity-100')

    rerender(<ImageWithLoading src={src} srcSet="https://example.com/large.jpg 720w" alt="Cover" />)
    const replacement = getImage(container)
    expect(replacement).not.toBe(first)
    expect(replacement).toHaveAttribute('srcset', 'https://example.com/large.jpg 720w')
    expect(replacement).toHaveClass('opacity-0')
    expect(getByRole('status')).toBeInTheDocument()
  })

  it('applies placeholderClassName to the loading overlay while keeping the base classes', () => {
    const { getByRole } = render(
      <ImageWithLoading
        src="https://example.com/image.jpg"
        alt=""
        placeholderClassName="animate-pulse bg-white/10"
      />
    )

    const status = getByRole('status')
    const overlay = status.closest('div.absolute')
    expect(overlay).not.toBeNull()
    expect(overlay).toHaveClass('absolute', 'inset-0', 'flex', 'items-center', 'justify-center')
    expect(overlay).toHaveClass('animate-pulse', 'bg-white/10')
  })

  it('invokes onLoad with the loaded image element', () => {
    const onLoadMock = vi.fn<(img: HTMLImageElement) => void>()
    const { getByRole } = render(
      <ImageWithLoading src="https://example.com/image.jpg" alt="" onLoad={onLoadMock} />
    )

    expect(getByRole('status')).toBeInTheDocument()

    act(() => {
      const img = document.querySelector('img')
      if (!img) {
        throw new Error('Image element not found')
      }
      Object.defineProperty(img, 'naturalWidth', { value: 300 })
      Object.defineProperty(img, 'naturalHeight', { value: 400 })
      img.dispatchEvent(new Event('load'))
    })

    expect(onLoadMock).toHaveBeenCalledTimes(1)
    const loadedImg = onLoadMock.mock.calls[0][0]
    expect(loadedImg.naturalWidth).toBe(300)
    expect(loadedImg.naturalHeight).toBe(400)
    // Spinner is gone once loaded
    // Removed noopWrite check
  })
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

describe('ImageWithLoading accessibility (issue #3069)', () => {
  it('requires an explicit alt decision and reflects meaningful alt text', () => {
    const { getByAltText } = render(
      <ImageWithLoading src="https://example.com/cover.jpg" alt="Cover art for Saga vol. 1" />
    )
    expect(getByAltText('Cover art for Saga vol. 1')).toBeInTheDocument()
  })

  it('treats alt="" as a deliberate decorative/empty-alt decision', () => {
    const { getByAltText } = render(
      <ImageWithLoading src="https://example.com/decorative.png" alt="" />
    )
    const img = getByAltText('')
    expect(img).toBeInTheDocument()
    expect(img).toHaveAttribute('alt', '')
  })

  it('reserves intrinsic dimensions via width/height to prevent layout shift', () => {
    const { container } = render(
      <ImageWithLoading
        src="https://example.com/cover.jpg"
        alt="Cover art"
        width={720}
        height={1080}
      />
    )
    const img = container.querySelector('img')
    expect(img).toHaveAttribute('width', '720')
    expect(img).toHaveAttribute('height', '1080')
  })

  it('defaults to lazy loading so below-the-fold images are deferred', () => {
    const { container } = render(
      <ImageWithLoading src="https://example.com/cover.jpg" alt="" />
    )
    expect(container.querySelector('img')).toHaveAttribute('loading', 'lazy')
  })

  it('forwards native fetch priority and keeps ordinary artwork at the browser default', () => {
    const { container, rerender } = render(
      <ImageWithLoading
        src="https://example.com/ambient.jpg"
        alt=""
        loading="lazy"
        fetchPriority="low"
      />,
    )
    expect(container.querySelector('img')).toHaveAttribute('fetchpriority', 'low')

    // Primary artwork omits the prop entirely: the browser chooses its own
    // priority instead of inheriting the decorative low hint.
    rerender(<ImageWithLoading src="https://example.com/primary.jpg" alt="" loading="eager" />)
    expect(container.querySelector('img')).not.toHaveAttribute('fetchpriority')

    rerender(
      <ImageWithLoading
        src="https://example.com/primary.jpg"
        alt=""
        loading="eager"
        fetchPriority="high"
      />,
    )
    expect(container.querySelector('img')).toHaveAttribute('fetchpriority', 'high')
  })

  it('allows eager loading for the hero/LCP image', () => {
    const { container } = render(
      <ImageWithLoading
        src="https://example.com/hero.jpg"
        alt="Hero image"
        loading="eager"
      />
    )
    expect(container.querySelector('img')).toHaveAttribute('loading', 'eager')
  })

  it('passes responsive srcset and sizes through unchanged', () => {
    const { container } = render(
      <ImageWithLoading
        src="https://example.com/cover.jpg"
        alt="Cover art"
        srcSet="https://example.com/cover-240.jpg 240w, https://example.com/cover-720.jpg 720w"
        sizes="(min-width: 1024px) 30vw, 90vw"
      />
    )
    const img = container.querySelector('img')
    expect(img).toHaveAttribute('srcset', 'https://example.com/cover-240.jpg 240w, https://example.com/cover-720.jpg 720w')
    expect(img).toHaveAttribute('sizes', '(min-width: 1024px) 30vw, 90vw')
  })

  it('renders WebP/AVIF source variants inside a picture element', () => {
    const { container } = render(
      <ImageWithLoading
        src="https://example.com/cover.jpg"
        alt="Cover art"
        sources={[
          { srcSet: 'https://example.com/cover.avif', type: 'image/avif' },
          { srcSet: 'https://example.com/cover.webp', type: 'image/webp' },
        ]}
      />
    )
    const picture = container.querySelector('picture')
    expect(picture).not.toBeNull()
    const sources = picture!.querySelectorAll('source')
    expect(sources).toHaveLength(2)
    expect(sources[0]).toHaveAttribute('type', 'image/avif')
    expect(sources[0]).toHaveAttribute('srcset', 'https://example.com/cover.avif')
    expect(sources[1]).toHaveAttribute('type', 'image/webp')
    expect(sources[1]).toHaveAttribute('srcset', 'https://example.com/cover.webp')
    const img = picture!.querySelector('img')
    expect(img).toHaveAttribute('alt', 'Cover art')
    expect(img).toHaveAttribute('src', 'https://example.com/cover.jpg')
  })
})

describe('ImageWithLoading unsafe cover URLs (#7128)', () => {
  it('emits no img load for a local-file URL and does not retry on rerender', () => {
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

  it('still renders valid neighboring artwork', () => {
    const { container } = render(
      <ImageWithLoading src="https://example.com/valid-cover.jpg" alt="Cover" />,
    )
    expect(container.querySelector('img')).toHaveAttribute('src', 'https://example.com/valid-cover.jpg')
  })

  it('drops unsafe srcset candidates while keeping safe ones', () => {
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

  it('renders no warm cover for an unsafe URL', () => {
    const { container } = render(
      <WarmCoverImage src="file:///covers/local.jpg" className="warm" testId="warm-cover" />,
    )
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelector('[data-testid="warm-cover"]')).not.toBeNull()
  })
})

describe('responsive currentSrc changes', () => {
  it('invokes onLoad again when the same element selects a new currentSrc', () => {
    const onLoad = vi.fn<(img: HTMLImageElement) => void>()
    const { container } = render(
      <ImageWithLoading src="https://example.com/fallback.jpg" srcSet="https://example.com/small.jpg 240w" alt="Cover" onLoad={onLoad} />,
    )
    const image = getImage(container)
    Object.defineProperty(image, 'currentSrc', { value: 'https://example.com/small.jpg', writable: true, configurable: true })
    fireEvent.load(image)
    expect(onLoad).toHaveBeenCalledTimes(1)

    Object.defineProperty(image, 'currentSrc', { value: 'https://example.com/large.jpg', writable: true, configurable: true })
    fireEvent.load(image)
    expect(onLoad).toHaveBeenCalledTimes(2)
    expect(onLoad).toHaveBeenLastCalledWith(image)
  })
})
