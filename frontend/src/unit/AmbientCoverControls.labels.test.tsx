import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { Controls } from '../components/AmbientCoverWall'

// #7536: the Roll Ready wall no longer renders this controls trio; the
// component remains in use by the compact gallery surfaces, where it still
// needs visible action labels instead of icon-only buttons.
describe('Ambient cover controls', () => {
  it('shows what each action affects without relying on icons or hover', () => {
    const props = {
      isPlaying: true, isExplicitlyPaused: false, controlsId: 'stage-cover-controls',
      onPrev: vi.fn(), onNext: vi.fn(), onToggle: vi.fn(),
    }
    const { rerender } = render(<Controls {...props} />)
    for (const [name, action] of [
      ['Previous creator', props.onPrev], ['Pause slideshow', props.onToggle],
      ['Next creator', props.onNext],
    ] as const) {
      const button = screen.getByRole('button', { name })
      expect(button).toHaveTextContent(name)
      expect(screen.getByText(name)).not.toHaveClass('invisible')
      fireEvent.click(button)
      expect(action).toHaveBeenCalledTimes(1)
    }
    rerender(<Controls {...props} isPlaying={false} isExplicitlyPaused />)
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()
    expect(screen.getByText('Play slideshow')).toHaveClass('col-start-1', 'row-start-1')
    expect(screen.getByText('Play slideshow')).not.toHaveClass('invisible')
    expect(screen.getByText('Pause slideshow')).toHaveClass('invisible')
  })
})
