import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { AmbientCoverGallery } from '../components/ambient/AmbientCoverGallery'
import { useCreatorShowcase } from '../hooks/useCreatorShowcase'
import type { ShowcaseResponse, ShowcaseScene } from '../services/api-creator-showcase'

vi.mock('../hooks/useCreatorShowcase', () => ({
  useCreatorShowcase: vi.fn(),
}))

const mockShowcase = vi.mocked(useCreatorShowcase)

function scene(key: string, name: string, rating: number, id: number): ShowcaseScene {
  return {
    kind: 'creator',
    creator_key: key,
    creator_name: name,
    average_rating: rating,
    rated_sample_count: 6,
    sample_is_partial: false,
    issues: [
      {
        issue_id: id,
        thread_id: id,
        series_title: `Series ${id}`,
        issue_number: '1',
        cover_image_url: `https://comicvine.gamespot.com/a/uploads/original/0/cover-${id}.jpg`,
        rating: rating,
      },
    ],
  }
}

function fixture(): ShowcaseResponse {
  return {
    scenes: [scene('creator:100', 'Writer One', 4.5, 1), scene('creator:200', 'Penciler Two', 3.5, 2)],
    coverage_note: null,
  }
}

function setMedia(matches: Record<string, boolean> = {}) {
  const matchMedia = (query: string): MediaQueryList => ({
    matches: matches[query] ?? false,
    media: query,
    onchange: null,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    addListener: () => undefined,
    removeListener: () => undefined,
    dispatchEvent: () => false,
  })
  window.matchMedia = vi.fn(matchMedia)
}

function renderGallery(props: { wideOnly?: boolean; paused?: boolean } = {}) {
  return render(
    <MemoryRouter>
      <AmbientCoverGallery composition="strip" {...props} />
    </MemoryRouter>,
  )
}

describe('AmbientCoverGallery', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    // Deterministic opening scene: the client varies the start by time bucket.
    vi.setSystemTime(new Date('2026-01-01T00:00:00Z'))
    setMedia()
    mockShowcase.mockReturnValue({ data: fixture(), isError: false })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('renders meaningful creator foreground and inert compact art', () => {
    renderGallery()
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    expect(screen.getByTestId('ambient-creator-link')).toHaveAttribute('href', '/creators/creator%3A100')
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('4.5 / 5 average')
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('6 rated issues')
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('4.5 / 5')
    const art = document.querySelector('.ambient-gallery__art')
    expect(art).toHaveAttribute('aria-hidden', 'true')
    const image = document.querySelector('.ambient-gallery__art img')
    expect(image).toHaveAttribute('alt', '')
    expect(image?.getAttribute('src')).toContain('scale_small')
  })

  it('omits a cover whose provider URL fails instead of leaving a blank tile', () => {
    const { container } = renderGallery()
    const image = container.querySelector('img')
    expect(image).not.toBeNull()
    if (image) fireEvent.error(image)
    expect(container.querySelector('.ambient-gallery__art img')).toBeNull()
  })

  it('advances, steps manually and never auto-resumes an explicit pause', () => {
    vi.useFakeTimers()
    renderGallery()
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')

    fireEvent.click(screen.getByRole('button', { name: 'Next cover scene' }))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Penciler Two')
    fireEvent.click(screen.getByRole('button', { name: 'Previous cover scene' }))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')

    fireEvent.click(screen.getByRole('button', { name: 'Pause cover slideshow' }))
    act(() => vi.advanceTimersByTime(40_000))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')

    fireEvent.click(screen.getByRole('button', { name: 'Play cover slideshow' }))
    act(() => vi.advanceTimersByTime(13_600))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Penciler Two')
  })

  it('varies the opening scene between fresh visits without reshuffling a mounted scene', () => {
    const first = renderGallery()
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    first.rerender(
      <MemoryRouter>
        <AmbientCoverGallery composition="strip" />
      </MemoryRouter>,
    )
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    first.unmount()

    vi.setSystemTime(new Date('2026-01-01T00:00:13.500Z'))
    renderGallery()
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Penciler Two')
  })

  it('stops rotation on hover alone', () => {
    const { unmount } = renderGallery()
    const gallery = screen.getByTestId('ambient-gallery-strip')
    fireEvent.mouseOver(gallery)
    expect(gallery).toHaveAttribute('data-interaction-paused', 'true')
    act(() => vi.advanceTimersByTime(40_000))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    unmount()
  })

  it('stops rotation while hovered, hidden, reduced-motion or rolled', () => {
    setMedia({ '(prefers-reduced-motion: reduce)': true })
    const { unmount } = renderGallery()
    expect(screen.getByRole('button', { name: 'Play cover slideshow' })).toBeInTheDocument()
    act(() => vi.advanceTimersByTime(40_000))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    unmount()

    setMedia()
    const { unmount: unmountBlocked } = renderGallery({ paused: true })
    act(() => vi.advanceTimersByTime(40_000))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    unmountBlocked()

    // Reset the time bucket so the fresh visit deterministically opens at 0.
    vi.setSystemTime(new Date('2026-01-01T00:00:00Z'))
    const { unmount: unmountHovered } = renderGallery()
    const gallery = screen.getByTestId('ambient-gallery-strip')
    fireEvent.mouseOver(gallery)
    expect(gallery).toHaveAttribute('data-interaction-paused', 'true')
    act(() => vi.advanceTimersByTime(40_000))
    expect(gallery).toHaveAttribute('data-interaction-paused', 'true')
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    fireEvent.mouseOut(gallery)
    act(() => vi.advanceTimersByTime(13_600))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Penciler Two')
    unmountHovered()
  })

  it('does not rotate for a hidden document', () => {
    vi.useFakeTimers()
    renderGallery()
    Object.defineProperty(document, 'hidden', { configurable: true, value: true })
    fireEvent(window, new Event('visibilitychange'))
    act(() => vi.advanceTimersByTime(40_000))
    expect(screen.getByTestId('ambient-scene-caption')).toHaveTextContent('Writer One')
    Object.defineProperty(document, 'hidden', { configurable: true, value: false })
  })

  it('renders fewer covers on phones and reads nothing for a hidden wide surface', () => {
    setMedia({ '(max-width: 767px)': true })
    mockShowcase.mockClear()
    mockShowcase.mockReturnValue({ data: fixture(), isError: false })
    renderGallery()
    expect(document.querySelectorAll('.ambient-gallery__cover').length).toBeLessThanOrEqual(3)

    mockShowcase.mockClear()
    // Even a cached sample from a visible surface must not render or load art
    // on a hidden wide-only surface.
    mockShowcase.mockReturnValue({ data: fixture(), isError: false })
    setMedia({ '(min-width: 1280px)': false })
    const { container } = renderGallery({ wideOnly: true })
    expect(container.querySelector('.ambient-gallery')).toBeNull()
    expect(mockShowcase).toHaveBeenCalledWith(false)
  })

  it('falls back quietly when the sample is empty or failed', () => {
    mockShowcase.mockReturnValue({ data: { scenes: [], coverage_note: null }, isError: false })
    const { container } = renderGallery()
    expect(container.querySelector('.ambient-gallery')).toBeNull()
    expect(screen.queryByRole('button')).toBeNull()
  })
})
