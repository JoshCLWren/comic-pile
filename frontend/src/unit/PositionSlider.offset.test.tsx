import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { expect, it, vi } from 'vitest'
import PositionSlider from '../components/PositionSlider'

it('shows the full signed offset for multi-position moves', () => {
  const current = { id: 4, title: 'Fourth', queue_position: 4 }
  const threads = [
    { id: 1, title: 'First', queue_position: 1 },
    { id: 2, title: 'Second', queue_position: 2 },
    { id: 3, title: 'Third', queue_position: 3 },
    current,
    { id: 5, title: 'Fifth', queue_position: 5 },
  ]

  render(
    <PositionSlider
      threads={threads}
      currentThread={current}
      onPositionSelect={vi.fn()}
      onCancel={vi.fn()}
    />,
  )

  const slider = screen.getByRole('slider')
  fireEvent.change(slider, { target: { value: '0' } })
  expect(screen.getByTestId('position-slider-offset')).toHaveTextContent('+3')

  fireEvent.change(slider, { target: { value: '4' } })
  expect(screen.getByTestId('position-slider-offset')).toHaveTextContent('-1')
})

it('submits exactly the position its preview shows', () => {
  const onPositionSelect = vi.fn()
  const current = { id: 4, title: 'Fourth', queue_position: 4 }
  const threads = [1, 2, 3, 4, 5].map((id) => ({
    id,
    title: id === 4 ? 'Fourth' : `Thread ${id}`,
    queue_position: id,
  }))

  render(
    <PositionSlider
      threads={threads}
      currentThread={current}
      onPositionSelect={onPositionSelect}
      onCancel={vi.fn()}
    />,
  )

  fireEvent.change(screen.getByRole('slider'), { target: { value: '1' } })
  const previewed = screen
    .getAllByTestId('position-preview-row')
    .find((row) => row.textContent?.includes('Fourth'))
  expect(previewed).toHaveAttribute('data-position', '2')

  fireEvent.click(screen.getByTestId('position-slider-confirm'))
  expect(onPositionSelect).toHaveBeenCalledWith(2)
})
