import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { Controls } from '../components/AmbientCoverWall'

describe('Roll cover controls', () => {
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
      fireEvent.click(button)
      expect(action).toHaveBeenCalledTimes(1)
    }
    rerender(<Controls {...props} isPlaying={false} isExplicitlyPaused />)
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toHaveTextContent('Play slideshow')
  })
})
