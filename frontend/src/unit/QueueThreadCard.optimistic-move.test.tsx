import { screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'

describe('QueueThreadCard optimistic move feedback (#7728)', () => {
  it('shows the optimistic destination and Moving marker while a move is pending', () => {
    renderCard(createMockThread({ queue_position: 161 }), { optimisticPosition: 1, isMoving: true })

    expect(screen.getByTestId('queue-thread-position')).toHaveTextContent('#1')
    expect(screen.getByTestId('queue-thread-moving')).toHaveTextContent('Moving…')
  })

  it('shows the saved position and no Moving marker when no move is pending', () => {
    renderCard(createMockThread({ queue_position: 161 }))

    expect(screen.getByTestId('queue-thread-position')).toHaveTextContent('#161')
    expect(screen.queryByTestId('queue-thread-moving')).not.toBeInTheDocument()
  })
})
