import { describe, expect, it, vi } from 'vitest'
import { render } from '@testing-library/react'
import ImageWithLoading, { WarmCoverImage } from '../components/ImageWithLoading'
import { resetCoverImageCacheForTests } from '../utils/coverImageSource'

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

  it('renders no warm cover for an unsafe URL', () => {
    resetCoverImageCacheForTests()
    const { container } = render(
      <WarmCoverImage src="file:///covers/local.jpg" className="warm" testId="warm-cover" />,
    )
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelector('[data-testid="warm-cover"]')).not.toBeNull()
  })
})
