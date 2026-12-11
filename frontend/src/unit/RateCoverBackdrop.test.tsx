import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { RateCoverBackdrop } from '../pages/RollPage/components/RateCoverBackdrop'

describe('RateCoverBackdrop (#6638)', () => {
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
