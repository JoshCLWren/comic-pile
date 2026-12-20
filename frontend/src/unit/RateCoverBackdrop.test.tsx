import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { RateCoverBackdrop } from '../pages/RollPage/components/RateCoverBackdrop'

const CSS = readFileSync(resolve(__dirname, '../roll-stage.css'), 'utf8')

describe('RateCoverBackdrop (#6638)', () => {
  it('keeps both artwork layers in one stacking context below the scrim', () => {
    const artBlock = CSS.slice(CSS.indexOf('.roll-rate-art {'), CSS.indexOf('.roll-rate-art-image'))
    expect(artBlock).toContain('isolation: isolate')
    const scrimBlock = CSS.slice(CSS.indexOf('.roll-rate-scrim {'), CSS.indexOf('.roll-rate-stage {'))
    expect(scrimBlock).toContain('z-index: 1')
  })

  it('keeps the warm cover and suppresses the spinner while the original decodes', () => {
    const { container } = render(
      <RateCoverBackdrop
        originalUrl="https://comicvine.gamespot.com/a/uploads/original/1/cover.jpg"
        warmUrl="https://comicvine.gamespot.com/a/uploads/scale_medium/1/cover.jpg"
        originalReady={false}
        showSpinner={false}
        transitionDurationMs={0}
        onOriginalLoad={vi.fn()}
      />,
    )
    expect(screen.getByTestId('roll-rate-warm-cover')).toBeInTheDocument()
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    const original = container.querySelector('.roll-rate-art-image img')
    expect(original?.getAttribute('style')).toContain('transition-duration')
    expect(original?.getAttribute('style')).toContain('0ms')
  })

  it('keeps the primary Rate artwork eager and at the browser default priority', () => {
    const { container } = render(
      <RateCoverBackdrop
        originalUrl="https://comicvine.gamespot.com/a/uploads/original/1/cover.jpg"
        warmUrl={null}
        originalReady={false}
        showSpinner={false}
        transitionDurationMs={0}
        onOriginalLoad={vi.fn()}
      />,
    )
    const original = container.querySelector('.roll-rate-art-image img')
    if (original == null) throw new Error('original image not rendered')
    expect(original).toHaveAttribute('loading', 'eager')
    // Winning Rate art is primary: it must not inherit the ambient low hint.
    expect(original).not.toHaveAttribute('fetchpriority')
  })

  it('reports the decoded original and marks the warm cover upgraded', () => {
    const onOriginalLoad = vi.fn()
    const { container } = render(
      <RateCoverBackdrop
        originalUrl="https://comicvine.gamespot.com/a/uploads/original/1/cover.jpg"
        warmUrl="https://comicvine.gamespot.com/a/uploads/scale_medium/1/cover.jpg"
        originalReady
        showSpinner={false}
        transitionDurationMs={120}
        onOriginalLoad={onOriginalLoad}
      />,
    )
    expect(screen.getByTestId('roll-rate-warm-cover')).toHaveClass('roll-rate-art-warm-upgraded')
    const original = container.querySelector('.roll-rate-art-image img')
    if (original == null) throw new Error('original image not rendered')
    fireEvent.load(original)
    expect(onOriginalLoad).toHaveBeenCalledTimes(1)
  })

  // #6663: one static phone-only top scrim behind the Back control #6671
  // placed over the winning cover. Structural guard only; the rendered
  // 390px behavior is proven in Chromium by
  // `issue-6663-rate-top-scrim.spec.ts`.
  it('renders a pointer-inert top scrim layer behind the phone Back control (#6663)', () => {
    render(
      <RateCoverBackdrop
        originalUrl={null}
        warmUrl={null}
        originalReady={false}
        showSpinner={false}
        transitionDurationMs={120}
        onOriginalLoad={vi.fn()}
      />,
    )
    const topScrim = screen.getByTestId('roll-rate-top-scrim')
    expect(topScrim).toBeInTheDocument()
    expect(topScrim).toHaveClass('roll-rate-top-scrim')
    // Sibling after the full-cover scrim, inside the pointer-inert backdrop,
    // so it can never intercept taps meant for the Back control above it.
    expect(topScrim.parentElement).toHaveClass('roll-rate-backdrop')
  })

  it('keeps the top scrim phone-only, short, and theme-token led (#6663)', () => {
    const baseBlock = CSS.slice(
      CSS.indexOf('.roll-rate-top-scrim {'),
      CSS.indexOf('.roll-rate-stage {'),
    )
    // Desktop (and any width above the phone band) renders no top scrim.
    expect(baseBlock).toContain('display: none')

    const mobileStart = CSS.indexOf('@media (max-width: 767px)')
    const mobileTopScrim = CSS.indexOf('.roll-rate-top-scrim {', mobileStart)
    expect(mobileTopScrim).toBeGreaterThan(mobileStart)
    const mobileBlock = CSS.slice(mobileTopScrim, CSS.indexOf('@media (prefers-reduced-motion: reduce)'))
    expect(mobileBlock).toContain('display: block')
    expect(mobileBlock).toContain('pointer-events: none')
    // Short strip anchored to the cover top, not a full-cover overlay.
    expect(mobileBlock).toContain('inset: 0 0 auto 0')
    expect(mobileBlock).toContain('height: 6rem')
    // Existing semantic surface token, fading to transparent: no raw color
    // and no change to rating colors, labels, or actions.
    expect(mobileBlock).toContain('linear-gradient(')
    expect(mobileBlock).toContain('var(--theme-bg-page)')
    expect(mobileBlock).toContain('transparent 100%')
  })

  it('renders only the shared rectangle and scrim when no art is available', () => {
    render(
      <RateCoverBackdrop
        originalUrl={null}
        warmUrl={null}
        originalReady={false}
        showSpinner
        transitionDurationMs={120}
        onOriginalLoad={vi.fn()}
      />,
    )
    expect(screen.getByTestId('roll-rate-art')).toBeInTheDocument()
    expect(screen.queryByTestId('roll-rate-warm-cover')).not.toBeInTheDocument()
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
  })
})
